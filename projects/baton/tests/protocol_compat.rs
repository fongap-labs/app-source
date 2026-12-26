mod common;

use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use common::{ADMIN_TOKEN, GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::Mutex;

fn admin_post(base: &str, path: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(format!("{base}{path}"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(body.to_string())
}

fn gateway_post(base: &str, path: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(format!("{base}{path}"))
        .bearer_auth(GATEWAY_KEY)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn responses_api_and_model_management_work_end_to_end() {
    let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
    let responses_capture = captured.clone();
    let mock = start_mock(
        Router::new()
            .route(
                "/v1/models",
                get(|| async {
                    Json(json!({
                        "object": "list",
                        "data": [
                            {"id": "gpt-6.1-sol", "object": "model"},
                            {"id": "gpt-6.1-pro", "object": "model"}
                        ]
                    }))
                }),
            )
            .route(
                "/v1/responses",
                post(move |Json(body): Json<Value>| {
                    let responses_capture = responses_capture.clone();
                    async move {
                        responses_capture.lock().unwrap().push(body.clone());
                        if body.get("stream").and_then(Value::as_bool) == Some(true) {
                            let mut sse = String::new();
                            sse.push_str("data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello\"}\n\n");
                            sse.push_str("data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":7,\"output_tokens\":3}}}\n\n");
                            return (
                                [(header::CONTENT_TYPE, "text/event-stream")],
                                sse,
                            ).into_response();
                        }
                        Json(json!({
                            "id": "resp-1",
                            "object": "response",
                            "model": body["model"],
                            "output": [{"type": "message", "content": [{"type": "output_text", "text": "hello"}]}],
                            "usage": {"input_tokens": 7, "output_tokens": 3},
                            "custom_upstream_field": "preserved"
                        }))
                        .into_response()
                    }
                }),
            )
            .route(
                "/v1/chat/completions",
                post(|Json(body): Json<Value>| async move {
                    let has_tools = body.get("tools").is_some();
                    if has_tools {
                        Json(json!({
                            "id": "chat-tools",
                            "object": "chat.completion",
                            "created": 1,
                            "model": body["model"],
                            "choices": [{"index": 0, "message": {
                                "role": "assistant",
                                "content": null,
                                "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "get_weather", "arguments": "{\"city\":\"Paris\"}"}}]
                            }, "finish_reason": "tool_calls"}],
                            "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
                        }))
                        .into_response()
                    } else {
                        Json(json!({
                            "id": "chat-1",
                            "object": "chat.completion",
                            "created": 1,
                            "model": body["model"],
                            "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
                            "usage": {"prompt_tokens": 4, "completion_tokens": 1, "total_tokens": 5}
                        }))
                        .into_response()
                    }
                }),
            ),
    )
    .await;

    let temp = TempDir::new("protocol-compat");
    let mut config = base_config(&temp);
    config.upstreams.push(baton::config::UpstreamConfig {
        id: "openai-upstream".to_string(),
        display_name: None,
        protocol: baton::config::Protocol::Openai,
        base_url: Some(format!("{}/v1", mock.base)),
        models: vec!["gpt-6.1-sol".to_string()],
        model_map: Default::default(),
        priority: 10,
        weight: 1,
        enabled: true,
        health: baton::config::HealthStatus::Healthy,
        quota: None,
        timeout_ms: 5000,
        rate_limit_rps: None,
        auth: Default::default(),
        headers: Default::default(),
        accounts: Vec::new(),
        legacy_headers: Default::default(),
    });
    let app = start_site(config, &temp).await;
    let base = &app.base;

    let response = gateway_post(
        base,
        "/v1/responses",
        json!({
            "model": "gpt-6.1-sol",
            "input": [{"role": "user", "content": "hi"}],
            "store": false,
            "reasoning": {"effort": "low"},
            "tools": [{"type": "function", "name": "get_weather"}]
        }),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(response.status(), 200);
    let payload: Value = response.json().await.unwrap();
    assert_eq!(payload["custom_upstream_field"], "preserved");
    assert_eq!(payload["usage"]["input_tokens"], 7);
    let sent = captured.lock().unwrap().last().unwrap().clone();
    assert_eq!(sent["reasoning"]["effort"], "low");
    assert_eq!(sent["tools"][0]["name"], "get_weather");
    assert_eq!(sent["store"], false);

    let sse = gateway_post(
        base,
        "/v1/responses",
        json!({"model": "gpt-6.1-sol", "input": "hi", "store": false, "stream": true}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(sse.status(), 200);
    let sse_text = sse.text().await.unwrap();
    assert!(sse_text.contains("response.output_text.delta"));
    assert!(sse_text.contains("response.completed"));

    let tools = gateway_post(
        base,
        "/v1/chat/completions",
        json!({
            "model": "gpt-6.1-sol",
            "messages": [{"role": "system", "content": "be brief"}, {"role": "user", "content": "weather?"}],
            "tools": [{"type": "function", "function": {"name": "get_weather", "parameters": {"type": "object"}}}]
        }),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(tools.status(), 200);
    let tools_payload: Value = tools.json().await.unwrap();
    assert_eq!(tools_payload["choices"][0]["message"]["tool_calls"][0]["function"]["name"], "get_weather");
    let followup = gateway_post(
        base,
        "/v1/chat/completions",
        json!({
            "model": "gpt-6.1-sol",
            "messages": [
                {"role": "system", "content": "be brief"},
                {"role": "user", "content": "weather?"},
                {"role": "assistant", "content": null, "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "get_weather", "arguments": "{}"}}]},
                {"role": "tool", "tool_call_id": "call_1", "content": "sunny"}
            ]
        }),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(followup.status(), 200);

    let created = admin_post(
        base,
        "/api/models",
        json!({"id": "fast", "displayName": "Fast", "aliases": ["quick"], "default": true}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(created.status(), 200);
    let models: Value = client()
        .get(format!("{base}/api/models"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(models["defaultModel"], "fast");

    let alias_call = gateway_post(
        base,
        "/v1/chat/completions",
        json!({"model": "default", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(alias_call.status(), 503, "default model has no upstream yet");

    let disabled = client()
        .put(format!("{base}/api/models/gpt-6.1-sol"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"id": "gpt-6.1-sol", "enabled": false}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(disabled.status(), 200);
    let denied = gateway_post(
        base,
        "/v1/chat/completions",
        json!({"model": "gpt-6.1-sol", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(denied.status(), 503);
    let preview: Value = admin_post(base, "/api/route-preview", json!({"model": "gpt-6.1-sol"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(preview["decision"], "deny");
    assert_eq!(preview["error_code"], "MODEL_DISABLED");

    let discovered = admin_post(
        base,
        "/api/models/discover",
        json!({"upstreamId": "openai-upstream", "apply": true}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(discovered.status(), 200);
    let discovered_payload: Value = discovered.json().await.unwrap();
    assert_eq!(discovered_payload["applied"], true);
    let after: Value = client()
        .get(format!("{base}/api/config"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(after["config"]["upstreams"][0]["models"]
        .as_array()
        .unwrap()
        .iter()
        .any(|model| model == "gpt-6.1-pro"));
}
