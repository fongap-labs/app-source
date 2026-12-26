mod common;

use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::{get, post};
use axum::response::IntoResponse;
use axum::{Json, Router};
use common::{ADMIN_TOKEN, GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

fn admin_post(base: &str, path: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(format!("{base}{path}"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(body.to_string())
}

fn admin_put(base: &str, path: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .put(format!("{base}{path}"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
}

fn admin_delete(base: &str, path: &str) -> reqwest::RequestBuilder {
    client()
        .delete(format!("{base}{path}"))
        .bearer_auth(ADMIN_TOKEN)
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn provider_crud_connection_test_and_live_forwarding_work_end_to_end() {
    let temp = TempDir::new("providers-e2e");
    let secret = "sk-test-provider-key-1234567890";
    let key_file = temp.write_file("provider.key", secret);
    let auth_capture = Arc::new(std::sync::Mutex::new(String::new()));
    let captured = auth_capture.clone();
    let models_status = Arc::new(AtomicU16::new(0));
    let models_status_mock = models_status.clone();
    let mock = start_mock(
        Router::new()
            .route(
                "/v1/models",
                get(move |headers: HeaderMap| {
                    let captured = captured.clone();
                    let models_status = models_status_mock.clone();
                    async move {
                        *captured.lock().unwrap() = headers
                            .get(header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        let forced = models_status.load(Ordering::SeqCst);
                        if forced != 0 {
                            return StatusCode::from_u16(forced)
                                .unwrap_or(StatusCode::BAD_GATEWAY)
                                .into_response();
                        }
                        Json(json!({
                            "object": "list",
                            "data": [
                                {"id": "real-fast-model", "object": "model"},
                                {"id": "real-smart-model", "object": "model"}
                            ]
                        }))
                        .into_response()
                    }
                }),
            )
            .route(
                "/v1/chat/completions",
                post(|Json(body): Json<Value>| async move {
                    Json(json!({
                        "id": "chatcmpl-e2e",
                        "object": "chat.completion",
                        "created": 1,
                        "model": body["model"],
                        "choices": [{"index": 0, "message": {"role": "assistant", "content": "pong"}, "finish_reason": "stop"}],
                        "usage": {"prompt_tokens": 2, "completion_tokens": 1, "total_tokens": 3}
                    }))
                }),
            ),
    )
    .await;
    let app = start_site(base_config(&temp), &temp).await;
    let base = &app.base;

    let presets: Value = client()
        .get(format!("{base}/api/presets"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let preset_ids = presets["presets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["id"].as_str())
        .collect::<Vec<_>>();
    for expected in ["openai", "anthropic", "gemini", "deepseek", "openrouter", "openai-compatible", "anthropic-compatible", "custom"] {
        assert!(preset_ids.contains(&expected), "missing preset {expected}");
    }

    let provider = json!({
        "id": "my-api",
        "displayName": "My Custom API",
        "protocol": "openai",
        "baseUrl": format!("{}/v1", mock.base),
        "keyFile": key_file,
        "defaultModel": "real-fast-model",
        "priority": 10,
        "weight": 2,
        "enabled": true
    });
    let created = admin_post(base, "/api/providers", provider.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 200);
    let created_payload: Value = created.json().await.unwrap();
    assert_eq!(created_payload["applied"], true);
    assert_eq!(created_payload["restartRequired"], false);

    let test = admin_post(base, "/api/providers/my-api/test", json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(test.status(), 200);
    let test_payload: Value = test.json().await.unwrap();
    assert_eq!(test_payload["status"], "ok");
    assert_eq!(test_payload["code"], "OK");
    assert_eq!(test_payload["models"].as_array().unwrap().len(), 2);
    assert_eq!(*auth_capture.lock().unwrap(), format!("Bearer {secret}"));

    let providers: Value = client()
        .get(format!("{base}/api/providers"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(providers["providers"][0]["keyRef"], "file");
    assert_eq!(providers["providers"][0]["hasKey"], true);
    assert!(!providers.to_string().contains(secret));
    let config_text = std::fs::read_to_string(temp.path().join("config.json")).unwrap();
    assert!(!config_text.contains(secret));

    let gateway = client()
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(GATEWAY_KEY)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"model": "real-fast-model", "messages": [{"role": "user", "content": "ping"}]}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(gateway.status(), 200);
    let gateway_body: Value = gateway.json().await.unwrap();
    assert_eq!(gateway_body["choices"][0]["message"]["content"], "pong");

    models_status.store(401, Ordering::SeqCst);
    let auth_failed: Value = admin_post(base, "/api/providers/my-api/test", json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(auth_failed["code"], "AUTH_FAILED");
    assert!(!auth_failed.to_string().contains(secret));
    models_status.store(429, Ordering::SeqCst);
    let rate_limited: Value = admin_post(base, "/api/providers/my-api/test", json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rate_limited["code"], "RATE_LIMITED");
    models_status.store(0, Ordering::SeqCst);

    let confirm: Value = admin_post(base, "/api/providers/my-api/test", json!({"probe": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(confirm["code"], "COST_CONFIRMATION_REQUIRED");
    assert_eq!(confirm["cost_warning"], true);

    let duplicate = admin_post(base, "/api/providers/my-api/duplicate", json!({"id": "my-api-copy"}))
        .send()
        .await
        .unwrap();
    assert_eq!(duplicate.status(), 200);
    let mut update = provider.clone();
    update["enabled"] = json!(false);
    update["apiKey"] = json!("");
    let updated = admin_put(base, "/api/providers/my-api", update)
        .send()
        .await
        .unwrap();
    assert_eq!(updated.status(), 200);
    let state: Value = client()
        .get(format!("{base}/api/state"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let entry = state["upstreams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "my-api")
        .unwrap();
    assert_eq!(entry["enabled"], false);

    assert_eq!(admin_delete(base, "/api/providers/my-api/key").send().await.unwrap().status(), 200);
    assert_eq!(admin_delete(base, "/api/providers/my-api").send().await.unwrap().status(), 200);
    let final_config: Value = client()
        .get(format!("{base}/api/config"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!final_config["config"]["upstreams"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["id"] == "my-api"));
}
