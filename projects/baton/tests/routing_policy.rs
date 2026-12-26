mod common;

use axum::http::header;
use axum::routing::post;
use axum::{Json, Router};
use common::{GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn gateway_post(base: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(GATEWAY_KEY)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
}

fn ok_reply(label: &str) -> Json<Value> {
    Json(json!({
        "id": "chat-1",
        "object": "chat.completion",
        "created": 1,
        "model": "m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": label}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
    }))
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn routing_modes_paid_fallback_control_and_session_affinity_take_effect() {
    let member_calls = Arc::new(AtomicUsize::new(0));
    let member_capture = member_calls.clone();
    let member = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(move |Json(_): Json<Value>| {
                let member_capture = member_capture.clone();
                async move {
                    member_capture.fetch_add(1, Ordering::SeqCst);
                    ok_reply("member")
                }
            }),
        ),
    )
    .await;
    let paid_calls = Arc::new(AtomicUsize::new(0));
    let paid_capture = paid_calls.clone();
    let paid = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(move |Json(_): Json<Value>| {
                let paid_capture = paid_capture.clone();
                async move {
                    paid_capture.fetch_add(1, Ordering::SeqCst);
                    ok_reply("paid")
                }
            }),
        ),
    )
    .await;

    let temp = TempDir::new("routing-policy");
    let mut config = base_config(&temp);
    config.upstreams = serde_json::from_value(json!([
        {
            "id": "member-api",
            "protocol": "openai",
            "base_url": format!("{}/v1", member.base),
            "models": ["m"],
            "priority": 50,
            "enabled": true
        },
        {
            "id": "paid-api",
            "protocol": "openai",
            "base_url": format!("{}/v1", paid.base),
            "models": ["m"],
            "priority": 10,
            "enabled": true
        }
    ]))
    .unwrap();
    config.subscriptions.push(baton::config::SubscriptionAccountConfig {
        id: "acc-1".to_string(),
        provider: "chatgpt-siwc".to_string(),
        email: None,
        upstream_id: "member-api".to_string(),
        enabled: true,
    });
    config.routing.mode = baton::config::RoutingMode::PreferMembership;
    config.routing.allow_paid_fallback = false;
    let app = start_site(config, &temp).await;
    let base = &app.base;

    let first = gateway_post(base, json!({"model": "m", "session_id": "s1", "messages": [{"role": "user", "content": "hi"}]}))
        .send().await.unwrap();
    assert_eq!(first.status(), 200);
    assert_eq!(first.json::<Value>().await.unwrap()["choices"][0]["message"]["content"], "member");
    assert_eq!(member_calls.load(Ordering::SeqCst), 1);
    assert_eq!(paid_calls.load(Ordering::SeqCst), 0);

    // Disable membership -> paid fallback is forbidden by default.
    let mut saved = serde_json::to_value(app.state.runtime().config.clone()).unwrap();
    saved["upstreams"][0]["enabled"] = json!(false);
    let blocked = client()
        .put(format!("{base}/api/config"))
        .bearer_auth(common::ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(saved.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), 200);
    let denied = gateway_post(base, json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}))
        .send().await.unwrap();
    assert_eq!(denied.status(), 503);
    assert_eq!(paid_calls.load(Ordering::SeqCst), 0);

    // Explicitly allow paid fallback -> next request uses paid API.
    let mut saved = serde_json::to_value(app.state.runtime().config.clone()).unwrap();
    saved["routing"]["allow_paid_fallback"] = json!(true);
    assert_eq!(
        client().put(format!("{base}/api/config"))
            .bearer_auth(common::ADMIN_TOKEN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(saved.to_string())
            .send().await.unwrap().status(),
        200
    );
    let fallback = gateway_post(base, json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}))
        .send().await.unwrap();
    assert_eq!(fallback.status(), 200);
    assert_eq!(fallback.json::<Value>().await.unwrap()["choices"][0]["message"]["content"], "paid");
    assert_eq!(paid_calls.load(Ordering::SeqCst), 1);

    // Manual mode pins to a single upstream.
    let mut saved = serde_json::to_value(app.state.runtime().config.clone()).unwrap();
    saved["upstreams"][0]["enabled"] = json!(true);
    saved["routing"]["mode"] = json!("manual");
    saved["routing"]["manual_upstream_id"] = json!("paid-api");
    assert_eq!(
        client().put(format!("{base}/api/config"))
            .bearer_auth(common::ADMIN_TOKEN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(saved.to_string())
            .send().await.unwrap().status(),
        200
    );
    let manual = gateway_post(base, json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}))
        .send().await.unwrap();
    assert_eq!(manual.json::<Value>().await.unwrap()["choices"][0]["message"]["content"], "paid");

    // Session affinity keeps the same session on its bound upstream even when priority changes.
    let mut saved = serde_json::to_value(app.state.runtime().config.clone()).unwrap();
    saved["routing"]["mode"] = json!("prefer_membership");
    saved["routing"]["manual_upstream_id"] = Value::Null;
    saved["upstreams"][0]["priority"] = json!(1);
    assert_eq!(
        client().put(format!("{base}/api/config"))
            .bearer_auth(common::ADMIN_TOKEN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(saved.to_string())
            .send().await.unwrap().status(),
        200
    );
    let pinned = gateway_post(base, json!({"model": "m", "session_id": "s1", "messages": [{"role": "user", "content": "again"}]}))
        .send().await.unwrap();
    assert_eq!(pinned.json::<Value>().await.unwrap()["choices"][0]["message"]["content"], "member");
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn upstream_timeout_does_not_auto_resubmit_to_another_provider() {
    let slow_calls = Arc::new(AtomicUsize::new(0));
    let slow_capture = slow_calls.clone();
    let slow = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(move || {
                let slow_capture = slow_capture.clone();
                async move {
                    slow_capture.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    ok_reply("slow")
                }
            }),
        ),
    )
    .await;
    let backup_calls = Arc::new(AtomicUsize::new(0));
    let backup_capture = backup_calls.clone();
    let backup = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(move || {
                let backup_capture = backup_capture.clone();
                async move {
                    backup_capture.fetch_add(1, Ordering::SeqCst);
                    ok_reply("backup")
                }
            }),
        ),
    )
    .await;

    let temp = TempDir::new("timeout-guards");
    let mut config = base_config(&temp);
    config.upstreams = serde_json::from_value(json!([
        {"id": "slow", "protocol": "openai", "base_url": format!("{}/v1", slow.base), "models": ["m"], "priority": 1, "timeout_ms": 200},
        {"id": "backup", "protocol": "openai", "base_url": format!("{}/v1", backup.base), "models": ["m"], "priority": 10}
    ]))
    .unwrap();
    let app = start_site(config, &temp).await;
    let response = gateway_post(&app.base, json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}))
        .send().await.unwrap();
    assert_eq!(response.status(), 502);
    assert_eq!(slow_calls.load(Ordering::SeqCst), 1);
    assert_eq!(backup_calls.load(Ordering::SeqCst), 0);
}
