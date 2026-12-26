mod common;

use axum::http::header;
use axum::routing::post;
use axum::{Json, Router};
use common::{ADMIN_TOKEN, GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

fn admin_put(base: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .put(format!("{base}/api/config"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn privacy_modes_custom_rules_and_preview_match_real_requests() {
    let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
    let capture = captured.clone();
    let mock = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<Value>| {
                let capture = capture.clone();
                async move {
                    capture.lock().unwrap().push(body.clone());
                    let echo = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
                    Json(json!({
                        "id": "chat-1",
                        "object": "chat.completion",
                        "created": 1,
                        "model": "m",
                        "choices": [{"index": 0, "message": {"role": "assistant", "content": echo}, "finish_reason": "stop"}],
                        "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
                    }))
                }
            }),
        ),
    )
    .await;

    let temp = TempDir::new("privacy-modes");
    let mut config = base_config(&temp);
    config.upstreams = serde_json::from_value(json!([{
        "id": "upstream",
        "protocol": "openai",
        "base_url": format!("{}/v1", mock.base),
        "models": ["m"]
    }]))
    .unwrap();
    config.privacy.mode = baton::config::PrivacyMode::Off;
    config.privacy.enabled = false;
    let app = start_site(config, &temp).await;
    let base = &app.base;
    const EMAIL: &str = concat!("demo", "@", "example.test");
    let secret_text = format!("联系 13800138000 或 {EMAIL}，令牌 sk-abcdefghijklmnop12345，项目 PROJECT-ABC123");
    let secret_text = secret_text.as_str();

    let send = || {
        client()
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth(GATEWAY_KEY)
            .header(header::CONTENT_TYPE, "application/json")
            .body(json!({"model": "m", "messages": [{"role": "user", "content": secret_text}]}).to_string())
    };

    let off = send().send().await.unwrap();
    assert_eq!(off.status(), 200);
    assert_eq!(
        off.json::<Value>().await.unwrap()["choices"][0]["message"]["content"],
        secret_text
    );
    assert_eq!(
        captured.lock().unwrap().last().unwrap()["messages"][0]["content"],
        secret_text
    );

    let mut standard = serde_json::to_value(app.state.runtime().config.clone()).unwrap();
    standard["privacy"]["mode"] = json!("standard");
    standard["privacy"]["enabled"] = json!(true);
    let saved = admin_put(base, standard.clone()).send().await.unwrap();
    assert_eq!(saved.status(), 200);
    assert_eq!(saved.json::<Value>().await.unwrap()["applied"], true);

    let preview: Value = client()
        .post(format!("{base}/api/mask-preview"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(json!({"text": secret_text}).to_string())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let preview_masked = preview["masked"].as_str().unwrap().to_string();
    assert!(preview_masked.contains("{{BATON_"));
    assert!(!preview_masked.contains("13800138000"));
    assert!(!preview_masked.contains(EMAIL));
    assert!(!preview_masked.contains("sk-abcdefghijklmnop12345"));

    let standard_call = send().send().await.unwrap();
    assert_eq!(standard_call.status(), 200);
    let upstream_body = captured.lock().unwrap().last().unwrap().clone();
    let upstream_text = upstream_body["messages"][0]["content"].as_str().unwrap();
    let normalize = |value: &str| -> String {
        let re = regex::Regex::new(r"\{\{BATON_([A-Z0-9_]+)_[0-9a-f]{8}_([0-9]+)\}\}").unwrap();
        re.replace_all(value, "{{BATON_${1}_${2}}}").into_owned()
    };
    assert_eq!(normalize(upstream_text), normalize(&preview_masked));
    assert_eq!(
        standard_call.json::<Value>().await.unwrap()["choices"][0]["message"]["content"],
        secret_text,
        "response must be restored to the client"
    );

    let mut custom = standard;
    custom["privacy"]["mode"] = json!("custom");
    custom["privacy"]["custom_rules"] = json!([{
        "kind": "PROJECT_CODE",
        "pattern": "(?P<secret>\\bPROJECT-[A-Z0-9]{6}\\b)"
    }]);
    custom["privacy"]["mask_tool_arguments"] = json!(false);
    assert_eq!(admin_put(base, custom).send().await.unwrap().status(), 200);

    let custom_preview: Value = client()
        .post(format!("{base}/api/mask-preview"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(json!({"text": "PROJECT-ABC123 13800138000"}).to_string())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(custom_preview["stats"]["PROJECT_CODE"], 1);
    assert_eq!(custom_preview["stats"]["PHONE"], 1);
    assert!(!custom_preview["masked"].as_str().unwrap().contains("PROJECT-ABC123"));

    let tool_call = client()
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(GATEWAY_KEY)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({
            "model": "m",
            "messages": [{"role": "user", "content": "PROJECT-ABC123"}],
            "tools": [{"type": "function", "function": {"name": "lookup", "parameters": {"type": "object"}}}],
            "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "lookup", "arguments": "{\"token\":\"PROJECT-ABC123\"}"}}]
        }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(tool_call.status(), 200);
    let tool_upstream = captured.lock().unwrap().last().unwrap().clone();
    assert!(tool_upstream["messages"][0]["content"].as_str().unwrap().contains("{{BATON_"));
    assert_eq!(tool_upstream["tool_calls"][0]["function"]["arguments"], "{\"token\":\"PROJECT-ABC123\"}");

    let state: Value = client()
        .get(format!("{base}/api/state"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state["privacy"]["mode"], "custom");
    assert!(state["privacy"]["warning"].as_str().unwrap().contains("工具参数"));
}
