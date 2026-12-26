mod common;

use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use common::{ADMIN_TOKEN, GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn fresh_install_becomes_configured_after_ui_save_and_gateway_key_is_stable() {
    let upstream = start_mock(
        Router::new().route(
            "/v1/models",
            get(|| async { Json(json!({"object": "list", "data": [{"id": "m"}]})) }),
        ),
    )
    .await;
    let temp = TempDir::new("review-fresh");
    let data_dir = temp.path().join("data");
    let mut config = base_config(&temp);
    config.storage.data_dir = Some(data_dir.clone());
    config.server.gateway_key_file = None;
    config.server.gateway_key_env = None;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = baton::app::AppState::build(
        config.clone(),
        Some(temp.path().join("config.json")),
        false,
        "127.0.0.1".to_string(),
        addr.port(),
    )
    .unwrap();
    let router = baton::server::build_router(state.clone());
    let _server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base = format!("http://127.0.0.1:{}", addr.port());

    let initial: Value = client()
        .get(format!("{base}/api/state"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(initial["configured"], false);
    let local_key = state.gateway_keys.first().unwrap().clone();
    let denied = client()
        .get(format!("{base}/v1/models"))
        .bearer_auth(&local_key)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 503);

    let created = client()
        .post(format!("{base}/api/providers"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(json!({"id": "fresh-api", "protocol": "openai", "baseUrl": format!("{}/v1", upstream.base), "models": ["m"]}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 200);

    let after: Value = client()
        .get(format!("{base}/api/state"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after["configured"], true);
    let models = client()
        .get(format!("{base}/v1/models"))
        .bearer_auth(&local_key)
        .send()
        .await
        .unwrap();
    assert_eq!(models.status(), 200);

    let first_key = std::fs::read_to_string(data_dir.join("gateway.key")).unwrap();
    let second = baton::app::AppState::build(
        config,
        Some(temp.path().join("config.json")),
        true,
        "127.0.0.1".to_string(),
        0,
    )
    .unwrap();
    assert_eq!(second.gateway_keys.first().unwrap(), &first_key);
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn provider_update_preserves_existing_fields_and_draft_test_does_not_store_key() {
    let captured_auth = Arc::new(std::sync::Mutex::new(String::new()));
    let capture = captured_auth.clone();
    let upstream = start_mock(
        Router::new()
            .route(
                "/v1/models",
                get(move |headers: header::HeaderMap| {
                    let capture = capture.clone();
                    async move {
                        *capture.lock().unwrap() = headers
                            .get(header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string();
                        Json(json!({"object": "list", "data": [{"id": "m"}]}))
                    }
                }),
            ),
    )
    .await;
    let temp = TempDir::new("review-provider");
    let mut config = base_config(&temp);
    config.upstreams.push(baton::config::UpstreamConfig {
        id: "rich".to_string(),
        display_name: None,
        protocol: baton::config::Protocol::Openai,
        base_url: Some(format!("{}/v1", upstream.base)),
        models: vec!["m".to_string()],
        model_map: Default::default(),
        priority: 10,
        weight: 1,
        enabled: true,
        health: baton::config::HealthStatus::Healthy,
        quota: Some(42.0),
        timeout_ms: 5000,
        rate_limit_rps: Some(3.5),
        auth: Default::default(),
        headers: [("x-custom".to_string(), "keep".to_string())].into_iter().collect(),
        accounts: vec![baton::config::AccountConfig {
            id: "acc-1".to_string(),
            weight: 1,
            enabled: true,
            auth: Default::default(),
            quota: Some(7.0),
        }],
        legacy_headers: Default::default(),
    });
    let app = start_site(config, &temp).await;
    let base = &app.base;

    let draft = client()
        .post(format!("{base}/api/providers/test"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(json!({"id": "draft", "protocol": "openai", "baseUrl": format!("{}/v1", upstream.base), "apiKey": "sk-draft-secret-1234567890"}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(draft.status(), 200);
    let draft_payload: Value = draft.json().await.unwrap();
    assert_eq!(draft_payload["status"], "ok");
    assert_eq!(*captured_auth.lock().unwrap(), "Bearer sk-draft-secret-1234567890");

    let updated = client()
        .put(format!("{base}/api/providers/rich"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"id": "rich", "priority": 20, "apiKey": ""}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(updated.status(), 200);
    let saved: Value = client()
        .get(format!("{base}/api/config"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let entry = saved["config"]["upstreams"][0].clone();
    assert_eq!(entry["priority"], 20);
    assert_eq!(entry["quota"], 42.0);
    assert_eq!(entry["rate_limit_rps"], 3.5);
    assert_eq!(entry["headers"]["x-custom"], "keep");
    assert_eq!(entry["accounts"][0]["id"], "acc-1");
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn subscription_action_rejects_path_traversal_ids() {
    let temp = TempDir::new("review-sub-path");
    let app = start_site(base_config(&temp), &temp).await;
    let base = &app.base;
    for malicious in ["..%2F..%2Fetc%2Fpasswd", "..", "a/b"] {
        let response = client()
            .post(format!("{base}/api/subscriptions/{malicious}/logout"))
            .bearer_auth(ADMIN_TOKEN)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-baton-csrf", "1")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404, "id {malicious} should be rejected");
    }
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn gateway_refreshes_expired_membership_token_on_401() {
    let valid_calls = Arc::new(AtomicUsize::new(0));
    let valid_capture = valid_calls.clone();
    let token_calls = Arc::new(AtomicUsize::new(0));
    let token_capture = token_calls.clone();
    let upstream = start_mock(
        Router::new()
            .route(
                "/token",
                post(move || {
                    let token_capture = token_capture.clone();
                    async move {
                        token_capture.fetch_add(1, Ordering::SeqCst);
                        Json(json!({
                            "access_token": "access-refreshed",
                            "refresh_token": "refresh-2",
                            "expires_in": 3600
                        }))
                    }
                }),
            )
            .route(
                "/v1/chat/completions",
            post(move |headers: header::HeaderMap, Json(body): Json<Value>| {
                let valid_capture = valid_capture.clone();
                async move {
                    let auth = headers
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if auth != "Bearer access-refreshed" {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "expired"}))).into_response();
                    }
                    valid_capture.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "id": "chat-1",
                        "object": "chat.completion",
                        "created": 1,
                        "model": body["model"],
                        "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
                        "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
                    }))
                    .into_response()
                }
            }),
        ),
    )
    .await;
    let temp = TempDir::new("review-member-refresh");
    let mut config = base_config(&temp);
    let key = format!("upstream:sub-acc-1");
    let keyring_ok = baton::config::credential::set_keyring_secret("baton", &key, "access-expired").is_ok();
    if !keyring_ok {
        let path = config.data_dir().join("subscriptions/sub-acc-1.token");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "access-expired").unwrap();
    }
    let auth = if !keyring_ok {
        baton::config::AuthConfig {
            key_file: Some(config.data_dir().join("subscriptions/sub-acc-1.token")),
            ..Default::default()
        }
    } else {
        baton::config::AuthConfig {
            keyring_service: Some("baton".to_string()),
            keyring_account: Some(key),
            ..Default::default()
        }
    };
    config.upstreams.push(baton::config::UpstreamConfig {
        id: "sub-acc-1".to_string(),
        display_name: None,
        protocol: baton::config::Protocol::Openai,
        base_url: Some(format!("{}/v1", upstream.base)),
        models: vec!["m".to_string()],
        model_map: Default::default(),
        priority: 10,
        weight: 1,
        enabled: true,
        health: baton::config::HealthStatus::Healthy,
        quota: None,
        timeout_ms: 5000,
        rate_limit_rps: None,
        auth,
        headers: Default::default(),
        accounts: Vec::new(),
        legacy_headers: Default::default(),
    });
    config.subscriptions.push(baton::config::SubscriptionAccountConfig {
        id: "acc-1".to_string(),
        provider: "chatgpt-siwc".to_string(),
        email: None,
        upstream_id: "sub-acc-1".to_string(),
        enabled: true,
    });
    let manager = baton::core::subscription::SubscriptionManager::new();
    let credential = baton::core::subscription::SubscriptionCredential {
        account_id: "acc-1".to_string(),
        provider: "chatgpt-siwc".to_string(),
        client_id: "oaiapp_test".to_string(),
        host_id: "urn:uuid:00000000-0000-4000-8000-000000000000".to_string(),
        email: None,
        subject: "user-1".to_string(),
        id_token: None,
        access_token: "access-expired".to_string(),
        refresh_token: "refresh-1".to_string(),
        scopes: vec!["chatgpt.tokens.use.direct".to_string()],
        expires_at_ms: 0,
        updated_at_ms: 0,
    };
    baton::core::subscription::save_credential(&config.data_dir(), &credential).unwrap();
    let app = start_site(config, &temp).await;
    let _ = manager;

    unsafe { std::env::set_var("BATON_SIWC_TOKEN_URL", format!("{}/token", upstream.base)) };
    let response = client()
        .post(format!("{}/v1/chat/completions", app.base))
        .bearer_auth(GATEWAY_KEY)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        200,
        "gateway should refresh expired membership token once (token endpoint hits: {})",
        token_calls.load(Ordering::SeqCst)
    );
    assert_eq!(valid_calls.load(Ordering::SeqCst), 1);
    unsafe { std::env::remove_var("BATON_SIWC_TOKEN_URL") };
}
