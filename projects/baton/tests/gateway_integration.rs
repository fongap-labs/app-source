mod common;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use baton::config::{Config, UpstreamConfig};
use bytes::Bytes;
use common::{GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn upstreams_from(value: Value) -> Vec<UpstreamConfig> {
    serde_json::from_value(value).expect("upstreams")
}

fn openai_ok(content: &str) -> Value {
    json!({
        "id": "chatcmpl-test",
        "object": "chat.completion",
        "model": "m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
    })
}

fn post_gateway(
    client: &reqwest::Client,
    base: &str,
    path: &str,
    body: Value,
) -> reqwest::RequestBuilder {
    client
        .post(format!("{base}{path}"))
        .bearer_auth(GATEWAY_KEY)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
}

#[tokio::test]
async fn same_protocol_forwarding_masks_maps_models_and_records_usage() {
    let captures = Arc::new(Mutex::new(Vec::<Value>::new()));
    let upstream_capture = captures.clone();
    let upstream = start_mock(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(move |Json(body): Json<Value>| {
                    let upstream_capture = upstream_capture.clone();
                    async move {
                        upstream_capture.lock().unwrap().push(body.clone());
                        let content = body["messages"][0]["content"].as_str().unwrap_or("");
                        Json(json!({
                            "id": "chatcmpl-test",
                            "object": "chat.completion",
                            "created": 1,
                            "model": body["model"],
                            "choices": [{
                                "index": 0,
                                "message": {"role": "assistant", "content": content},
                                "finish_reason": "stop"
                            }],
                            "usage": {"prompt_tokens": 2, "completion_tokens": 3, "total_tokens": 5}
                        }))
                    }
                }),
            )
            .with_state(()),
    )
    .await;
    let temp = TempDir::new("forward");
    let mut config = base_config(&temp);
    config.privacy.enabled = true;
    config
        .model_aliases
        .insert("fast".to_string(), "gpt-mini".to_string());
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["gpt-mini"],
        "model_map": {"gpt-mini": "gpt-mini-actual"}
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let secret = "sk-".to_string() + &"c".repeat(24);
    let content = format!("use {secret}");
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "fast", "messages": [{"role": "user", "content": content}]}),
    )
    .send()
    .await
    .expect("send");
    assert_eq!(response.status(), 200);
    let payload: Value = response.json().await.expect("json");
    assert_eq!(payload["choices"][0]["message"]["content"], content);
    assert_eq!(payload["usage"]["total_tokens"], 5);
    let captured = captures.lock().unwrap().clone();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0]["model"], "gpt-mini-actual");
    let forwarded = captured[0]["messages"][0]["content"].as_str().unwrap();
    assert!(!forwarded.contains(&secret));
    assert!(forwarded.contains("{{BATON_API_KEY_"));

    let logs = http
        .get(format!("{}/api/logs?limit=5", app.base))
        .bearer_auth(common::ADMIN_TOKEN)
        .send()
        .await
        .expect("logs")
        .json::<Value>()
        .await
        .expect("logs json");
    let entries = logs["logs"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["model"], "fast");
    assert_eq!(entries[0]["provider"], "primary");
    assert_eq!(entries[0]["input_tokens"], 2);
    assert_eq!(entries[0]["output_tokens"], 3);
    assert_eq!(entries[0]["status"], 200);
}

#[tokio::test]
async fn failover_retries_503_but_not_400() {
    let primary_hits = Arc::new(AtomicUsize::new(0));
    let fallback_hits = Arc::new(AtomicUsize::new(0));
    let primary_state = primary_hits.clone();
    let primary = start_mock(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(move || {
                    let state = primary_state.clone();
                    async move {
                        state.fetch_add(1, Ordering::SeqCst);
                        (
                            StatusCode::SERVICE_UNAVAILABLE,
                            Json(json!({"error": {"message": "busy"}})),
                        )
                    }
                }),
            )
            .with_state(()),
    )
    .await;
    let fallback_state = fallback_hits.clone();
    let fallback = start_mock(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(move || {
                    let state = fallback_state.clone();
                    async move {
                        state.fetch_add(1, Ordering::SeqCst);
                        Json(json!({
                            "id": "chatcmpl-fallback",
                            "object": "chat.completion",
                            "model": "m",
                            "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
                            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
                        }))
                    }
                }),
            )
            .with_state(()),
    )
    .await;
    let temp = TempDir::new("failover");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([
        {"id": "primary", "protocol": "openai", "base_url": format!("{}/v1", primary.base), "models": ["m"], "priority": 1},
        {"id": "fallback", "protocol": "openai", "base_url": format!("{}/v1", fallback.base), "models": ["m"], "priority": 2}
    ]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("send");
    assert_eq!(response.status(), 200);
    assert_eq!(primary_hits.load(Ordering::SeqCst), 1);
    assert_eq!(fallback_hits.load(Ordering::SeqCst), 1);

    let rejecting = start_mock(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": {"message": "bad model"}})),
            )
        }),
    ))
    .await;
    let untouched_hits = Arc::new(AtomicUsize::new(0));
    let untouched_state = untouched_hits.clone();
    let untouched = start_mock(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(move || {
                    let state = untouched_state.clone();
                    async move {
                        state.fetch_add(1, Ordering::SeqCst);
                        Json(json!({"choices": [{"message": {"content": "unexpected"}}]}))
                    }
                }),
            )
            .with_state(()),
    )
    .await;
    let temp = TempDir::new("no-failover-400");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([
        {"id": "primary", "protocol": "openai", "base_url": format!("{}/v1", rejecting.base), "models": ["m"], "priority": 1},
        {"id": "fallback", "protocol": "openai", "base_url": format!("{}/v1", untouched.base), "models": ["m"], "priority": 2}
    ]));
    let app = start_site(config, &temp).await;
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("send 400");
    assert_eq!(response.status(), 400);
    let body: Value = response.json().await.expect("json");
    assert_eq!(body["error"]["message"], "bad model");
    assert_eq!(untouched_hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn streaming_sse_unmasks_split_placeholders_and_records_usage() {
    let upstream = start_mock(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(|Json(body): Json<Value>| async move {
                    let masked = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
                    let midpoint = masked.len() / 2;
                    let first = &masked[..midpoint];
                    let second = &masked[midpoint..];
                    let event_one = format!(
                        "data: {}\n\n",
                        json!({"id": "c1", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"content": first}}]})
                    );
                    let event_two = format!(
                        "data: {}\n\n",
                        json!({"id": "c1", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"content": second}}]})
                    );
                    let event_three = "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":3,\"total_tokens\":8}}\n\n".to_string();
                    let event_four = "data: [DONE]\n\n".to_string();
                    let chunks = vec![event_one, event_two, event_three, event_four]
                        .into_iter()
                        .map(|chunk| Ok::<Bytes, Infallible>(Bytes::from(chunk)));
                    Response::builder()
                        .status(200)
                        .header(header::CONTENT_TYPE, "text/event-stream")
                        .body(Body::from_stream(futures_util::stream::iter(chunks)))
                        .unwrap()
                }),
            ),
    )
    .await;
    let temp = TempDir::new("sse");
    let mut config = base_config(&temp);
    config.privacy.enabled = true;
    config.upstreams = upstreams_from(json!([
        {"id": "primary", "protocol": "openai", "base_url": format!("{}/v1", upstream.base), "models": ["m"]}
    ]));
    let app = start_site(config, &temp).await;
    let http = client();
    let secret = "sk-".to_string() + &"d".repeat(24);
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "m", "stream": true, "messages": [{"role": "user", "content": secret}]}),
    )
    .send()
    .await
    .expect("stream send");
    assert_eq!(response.status(), 200);
    assert!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/event-stream")
    );
    let text = response.text().await.expect("stream text");
    assert!(text.contains("[DONE]"));
    assert!(text.contains(&secret));
    assert!(!text.contains("{{BATON_"));

    let mut recorded = None;
    for _ in 0..40 {
        {
            let ledger = app.state.ledger.lock().unwrap();
            if let Some(last) = ledger.logs.last() {
                recorded = Some(last.clone());
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let log = recorded.expect("stream log");
    assert_eq!(log.input_tokens, 5);
    assert_eq!(log.output_tokens, 3);
    assert_eq!(log.status, 200);
    assert!(log.stream);
    assert_eq!(log.error_code, None);
}

struct DropFlag(Arc<AtomicBool>);
impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn client_disconnect_cancels_upstream_stream() {
    let dropped = Arc::new(AtomicBool::new(false));
    let dropped_upstream = dropped.clone();
    let upstream = start_mock(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(move || {
                    let dropped = dropped_upstream.clone();
                    async move {
                        let guard = DropFlag(dropped);
                        let stream = futures_util::stream::unfold((0usize, guard), |(index, guard)| async move {
                            if index == 0 {
                                let chunk = Bytes::from_static(
                                    b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"first\"}}]}\n\n",
                                );
                                Some((Ok::<Bytes, Infallible>(chunk), (1, guard)))
                            } else {
                                tokio::time::sleep(Duration::from_secs(10)).await;
                                Some((Ok(Bytes::from_static(b"")), (index + 1, guard)))
                            }
                        });
                        Response::builder()
                            .status(200)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from_stream(stream))
                            .unwrap()
                    }
                }),
            ),
    )
    .await;
    let temp = TempDir::new("cancel");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([
        {"id": "primary", "protocol": "openai", "base_url": format!("{}/v1", upstream.base), "models": ["m"], "timeout_ms": 30000}
    ]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "m", "stream": true, "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("send");
    assert_eq!(response.status(), 200);
    let mut stream = response.bytes_stream();
    let first = stream.next().await.expect("chunk").expect("ok");
    assert!(std::str::from_utf8(&first).unwrap().contains("first"));
    drop(stream);
    let mut cancelled = false;
    for _ in 0..80 {
        if dropped.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        cancelled,
        "upstream stream was not cancelled after client disconnect"
    );
}

#[tokio::test]
async fn cross_protocol_openai_to_anthropic_conversion() {
    let captures = Arc::new(Mutex::new(Vec::<(HeaderMap, Value)>::new()));
    let upstream_capture = captures.clone();
    let upstream = start_mock(Router::new().route(
        "/v1/messages",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let upstream_capture = upstream_capture.clone();
            async move {
                upstream_capture
                    .lock()
                    .unwrap()
                    .push((headers, body.clone()));
                Json(json!({
                    "id": "msg_test",
                    "type": "message",
                    "role": "assistant",
                    "model": body["model"],
                    "content": [
                        {"type": "text", "text": "converted answer"},
                        {"type": "tool_use", "id": "toolu_1", "name": "lookup", "input": {"q": "x"}}
                    ],
                    "stop_reason": "tool_use",
                    "usage": {"input_tokens": 11, "output_tokens": 7}
                }))
            }
        }),
    ))
    .await;
    let temp = TempDir::new("convert");
    let key_file = temp.write_file("upstream.key", "upstream-secret-key");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([{
        "id": "anthropic-primary",
        "protocol": "anthropic",
        "base_url": upstream.base,
        "models": ["claude"],
        "model_map": {"claude": "claude-actual"},
        "auth": {"key_file": key_file}
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({
            "model": "claude",
            "max_tokens": 128,
            "messages": [
                {"role": "system", "content": "be brief"},
                {"role": "user", "content": "hello"}
            ],
            "tools": [{"type": "function", "function": {"name": "lookup", "parameters": {"type": "object", "properties": {}}}}]
        }),
    )
    .send()
    .await
    .expect("send");
    assert_eq!(response.status(), 200);
    let payload: Value = response.json().await.expect("json");
    assert_eq!(
        payload["choices"][0]["message"]["content"],
        "converted answer"
    );
    assert_eq!(payload["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(
        payload["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
        "lookup"
    );
    assert_eq!(payload["usage"]["prompt_tokens"], 11);
    assert_eq!(payload["usage"]["completion_tokens"], 7);
    let captures = captures.lock().unwrap();
    assert_eq!(captures.len(), 1);
    let (headers, body) = &captures[0];
    assert_eq!(headers.get("x-api-key").unwrap(), "upstream-secret-key");
    assert_eq!(headers.get("anthropic-version").unwrap(), "2023-06-01");
    assert_eq!(body["model"], "claude-actual");
    assert_eq!(body["system"], "be brief");
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["tools"][0]["name"], "lookup");
}

#[tokio::test]
async fn gemini_endpoint_converts_to_openai_upstream() {
    let upstream = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["model"], "gpt-mini");
                Json(json!({
                    "id": "chatcmpl-gemini",
                    "object": "chat.completion",
                    "model": "gpt-mini",
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": "gemini answer"}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 4, "completion_tokens": 2, "total_tokens": 6}
                }))
            }),
        ),
    )
    .await;
    let temp = TempDir::new("gemini");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([{
        "id": "openai-primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["gpt-mini"]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1beta/models/gpt-mini:generateContent",
        json!({
            "contents": [{"role": "user", "parts": [{"text": "hello"}]}],
            "generationConfig": {"temperature": 0.1, "maxOutputTokens": 64}
        }),
    )
    .send()
    .await
    .expect("send");
    assert_eq!(response.status(), 200);
    let payload: Value = response.json().await.expect("json");
    assert_eq!(
        payload["candidates"][0]["content"]["parts"][0]["text"],
        "gemini answer"
    );
    assert_eq!(payload["usageMetadata"]["totalTokenCount"], 6);
}

#[tokio::test]
async fn cross_protocol_streaming_openai_inbound_from_anthropic_upstream() {
    let captured = Arc::new(Mutex::new(Vec::<Value>::new()));
    let capture_handler = captured.clone();
    let upstream = start_mock(
        Router::new()
            .route(
                "/v1/messages",
                post(move |Json(body): Json<Value>| {
                    let capture = capture_handler.clone();
                    async move {
                        capture.lock().unwrap().push(body);
                        let events = vec![
                            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude\",\"content\":[],\"usage\":{\"input_tokens\":9,\"output_tokens\":0}}}\n\n",
                            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
                            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello \"}}\n\n",
                            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"world\"}}\n\n",
                            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
                            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":4}}\n\n",
                            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
                        ]
                        .into_iter()
                        .map(|chunk| Ok::<Bytes, Infallible>(Bytes::from_static(chunk.as_bytes())));
                        Response::builder()
                            .status(200)
                            .header(header::CONTENT_TYPE, "text/event-stream")
                            .body(Body::from_stream(futures_util::stream::iter(events)))
                            .unwrap()
                    }
                }),
            ),
    )
    .await;
    let temp = TempDir::new("stream-openai-anthropic");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([{
        "id": "anthropic-primary",
        "protocol": "anthropic",
        "base_url": upstream.base,
        "models": ["claude"]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "claude", "stream": true, "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("stream");
    assert_eq!(response.status(), 200);
    let body = response.text().await.expect("body");
    assert!(body.contains("data: [DONE]"));
    let mut text = String::new();
    let mut finish_reason = None;
    let mut usage = None;
    for line in body.lines() {
        if let Some(data) = line.strip_prefix("data: ") {
            if data == "[DONE]" {
                continue;
            }
            let value: Value = serde_json::from_str(data).expect("chunk json");
            if let Some(content) = value["choices"][0]["delta"]["content"].as_str() {
                text.push_str(content);
            }
            if let Some(reason) = value["choices"][0]["finish_reason"].as_str() {
                finish_reason = Some(reason.to_string());
            }
            if value.get("usage").is_some() {
                usage = Some(value["usage"].clone());
            }
        }
    }
    assert_eq!(text, "Hello world");
    assert_eq!(finish_reason.as_deref(), Some("stop"));
    let usage = usage.expect("usage chunk");
    assert_eq!(usage["prompt_tokens"], 9);
    assert_eq!(usage["completion_tokens"], 4);
    assert_eq!(usage["total_tokens"], 13);
    let captured = captured.lock().unwrap();
    assert_eq!(captured[0]["stream"], true);
    assert_eq!(captured[0]["model"], "claude");
}

#[tokio::test]
async fn cross_protocol_streaming_anthropic_inbound_from_openai_upstream_with_tools() {
    let upstream = start_mock(
        Router::new()
            .route(
                "/v1/chat/completions",
                post(|| async {
                    let chunks = vec![
                        "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Let me check\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"lookup\",\"arguments\":\"\"}}]},\"finish_reason\":null}]}\n\n",
                        "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"q\\\":\"}}]},\"finish_reason\":null}]}\n\n",
                        "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"x\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
                        "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
                        "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":4,\"total_tokens\":11}}\n\n",
                        "data: [DONE]\n\n",
                    ]
                    .into_iter()
                    .map(|chunk| Ok::<Bytes, Infallible>(Bytes::from_static(chunk.as_bytes())));
                    Response::builder()
                        .status(200)
                        .header(header::CONTENT_TYPE, "text/event-stream")
                        .body(Body::from_stream(futures_util::stream::iter(chunks)))
                        .unwrap()
                }),
            ),
    )
    .await;
    let temp = TempDir::new("stream-anthropic-openai");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([{
        "id": "openai-primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["gpt-mini"]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/messages",
        json!({
            "model": "gpt-mini",
            "max_tokens": 64,
            "stream": true,
            "messages": [{"role": "user", "content": "hi"}],
            "tools": [{"name": "lookup", "input_schema": {"type": "object", "properties": {}}}]
        }),
    )
    .send()
    .await
    .expect("stream");
    assert_eq!(response.status(), 200);
    let body = response.text().await.expect("body");
    assert!(body.contains("event: message_start"));
    assert!(body.contains("event: content_block_start"));
    assert!(body.contains("\"type\":\"text_delta\""));
    assert!(body.contains("Let me check"));
    assert!(body.contains("\"type\":\"tool_use\""));
    assert!(body.contains("\"id\":\"call_1\""));
    assert!(body.contains("\"name\":\"lookup\""));
    assert!(body.contains("\"type\":\"input_json_delta\""));
    assert!(body.contains("event: message_delta"));
    assert!(body.contains("\"stop_reason\":\"tool_use\""));
    assert!(body.contains("event: message_stop"));
    let mut recorded = None;
    for _ in 0..40 {
        {
            let ledger = app.state.ledger.lock().unwrap();
            if let Some(last) = ledger.logs.last() {
                recorded = Some(last.clone());
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let log = recorded.expect("stream log");
    assert_eq!(log.input_tokens, 7);
    assert_eq!(log.output_tokens, 4);
    assert_eq!(log.error_code, None);
    assert!(log.stream);
}

#[tokio::test]
async fn cross_protocol_streaming_gemini_inbound_from_openai_upstream() {
    let upstream = start_mock(
        Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                let chunks = vec![
                    "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"from openai\"},\"finish_reason\":null}]}\n\n",
                    "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"gpt-mini\",\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2,\"total_tokens\":5}}\n\n",
                    "data: [DONE]\n\n",
                ]
                .into_iter()
                .map(|chunk| Ok::<Bytes, Infallible>(Bytes::from_static(chunk.as_bytes())));
                Response::builder()
                    .status(200)
                    .header(header::CONTENT_TYPE, "text/event-stream")
                    .body(Body::from_stream(futures_util::stream::iter(chunks)))
                    .unwrap()
            }),
        ),
    )
    .await;
    let temp = TempDir::new("stream-gemini-openai");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([{
        "id": "openai-primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["gpt-mini"]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1beta/models/gpt-mini:streamGenerateContent?alt=sse",
        json!({"contents": [{"role": "user", "parts": [{"text": "hello"}]}]}),
    )
    .send()
    .await
    .expect("stream");
    assert_eq!(response.status(), 200);
    let body = response.text().await.expect("body");
    assert!(body.contains("from openai"));
    let mut finish = None;
    let mut usage = None;
    for line in body.lines() {
        if let Some(data) = line.strip_prefix("data: ") {
            let value: Value = serde_json::from_str(data).expect("gemini chunk");
            if let Some(reason) = value["candidates"][0]["finishReason"].as_str() {
                finish = Some(reason.to_string());
            }
            if value.get("usageMetadata").is_some() {
                usage = Some(value["usageMetadata"].clone());
            }
        }
    }
    assert_eq!(finish.as_deref(), Some("STOP"));
    let usage = usage.expect("usage metadata");
    assert_eq!(usage["promptTokenCount"], 3);
    assert_eq!(usage["candidatesTokenCount"], 2);
}

#[tokio::test]
async fn concurrency_limit_rejects_excess_requests_and_releases_after_completion() {
    let upstream = start_mock(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            Json(openai_ok("slow"))
        }),
    ))
    .await;
    let temp = TempDir::new("concurrency");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.limits.max_concurrent_requests = 1;
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["m"]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let base = app.base.clone();
    let http_first = http.clone();
    let first = tokio::spawn(async move {
        post_gateway(
            &http_first,
            &base,
            "/v1/chat/completions",
            json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
        )
        .send()
        .await
        .expect("first")
    });
    tokio::time::sleep(Duration::from_millis(60)).await;
    let second = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("second");
    assert_eq!(second.status(), 503);
    let payload: Value = second.json().await.expect("json");
    assert_eq!(payload["error"]["code"], "SERVER_BUSY");
    let first = first.await.expect("first join");
    assert_eq!(first.status(), 200);
    let third = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("third");
    assert_eq!(third.status(), 200);
}

#[tokio::test]
async fn ensures_config_validation_rejects_plaintext_headers() {
    let config = Config {
        upstreams: upstreams_from(json!([{
            "id": "a",
            "protocol": "openai",
            "base_url": "http://127.0.0.1:1/v1",
            "models": ["m"]
        }])),
        ..Config::default()
    };
    let normalized = config.clone().normalized();
    assert!(normalized.is_ok());
    let mut bad = config.clone();
    bad.upstreams[0]
        .headers
        .insert("authorization".to_string(), "Bearer x".to_string());
    assert!(bad.normalized().is_err());
}

#[tokio::test]
async fn upstream_request_headers_do_not_leak_secret_into_logs() {
    let upstream = start_mock(Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": {"message": "bad"}})),
            )
        }),
    ))
    .await;
    let temp = TempDir::new("no-leak");
    let key_file = temp.write_file("upstream.key", "upstream-secret-value");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["m"],
        "auth": {"key_file": key_file}
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = post_gateway(
        &http,
        &app.base,
        "/v1/chat/completions",
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("send");
    assert_eq!(response.status(), 400);
    let state = http
        .get(format!("{}/api/state", app.base))
        .bearer_auth(common::ADMIN_TOKEN)
        .send()
        .await
        .expect("state")
        .text()
        .await
        .expect("state text");
    assert!(!state.contains("upstream-secret-value"));
    let logs = http
        .get(format!("{}/api/logs", app.base))
        .bearer_auth(common::ADMIN_TOKEN)
        .send()
        .await
        .expect("logs")
        .text()
        .await
        .expect("logs text");
    assert!(!logs.contains("upstream-secret-value"));
}
