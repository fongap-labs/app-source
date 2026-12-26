mod common;

use axum::http::header;
use axum::routing::post;
use axum::{Json, Router};
use common::{ADMIN_TOKEN, GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use serde_json::{Value, json};

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn usage_statistics_diagnostics_and_sanitized_export_use_real_data() {
    let mock = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(|Json(body): Json<Value>| async move {
                Json(json!({
                    "id": "chat-1",
                    "object": "chat.completion",
                    "created": 1,
                    "model": body["model"],
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}
                }))
            }),
        ),
    )
    .await;
    let temp = TempDir::new("analytics");
    let key_file = temp.write_file("provider.key", "sk-real-secret-0123456789abcdef");
    let mut config = base_config(&temp);
    config.upstreams = serde_json::from_value(json!([{
        "id": "upstream-a",
        "protocol": "openai",
        "base_url": format!("{}/v1", mock.base),
        "models": ["m1"],
        "auth": {"key_file": key_file}
    }]))
    .unwrap();
    let app = start_site(config, &temp).await;
    let base = &app.base;

    for _ in 0..3 {
        let response = client()
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth(GATEWAY_KEY)
            .header("x-baton-client", "delta-agent")
            .header(header::CONTENT_TYPE, "application/json")
            .body(json!({"model": "m1", "messages": [{"role": "user", "content": "hi"}]}).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
    }

    for (period, group) in [
        ("today", "client"),
        ("7d", "provider"),
        ("30d", "model"),
        ("today", "account"),
    ] {
        let usage: Value = client()
            .get(format!("{base}/api/usage?period={period}&group={group}"))
            .bearer_auth(ADMIN_TOKEN)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(usage["estimated"], false);
        assert_eq!(usage["totals"]["requests"], 3);
        assert_eq!(usage["totals"]["successes"], 3);
        assert_eq!(usage["totals"]["input_tokens"], 15);
        assert_eq!(usage["totals"]["output_tokens"], 6);
        assert_eq!(usage["totals"]["success_rate"], 100.0);
        assert!(usage["groups"].as_array().unwrap().len() >= 1);
    }
    let by_client: Value = client()
        .get(format!("{base}/api/usage?period=today&group=client"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(by_client["groups"][0]["key"], "delta-agent");

    let diagnostics: Value = client()
        .get(format!("{base}/api/diagnostics"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(diagnostics["checks"].as_array().unwrap().len(), 7);
    assert!(!diagnostics.to_string().contains("sk-real-secret-0123456789abcdef"));

    let exported = client()
        .get(format!("{base}/api/config/export"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(exported.status(), 200);
    let export_text = exported.text().await.unwrap();
    assert!(!export_text.contains("sk-real-secret-0123456789abcdef"));
    assert!(export_text.contains("key_file"));
}
