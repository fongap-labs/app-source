mod common;

use axum::routing::post;
use axum::{Json, Router};
use baton::config::UpstreamConfig;
use common::{GATEWAY_KEY, TempDir, base_config, client, start_mock, start_site};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn upstreams_from(value: Value) -> Vec<UpstreamConfig> {
    serde_json::from_value(value).expect("upstreams")
}

fn gateway_request(client: &reqwest::Client, base: &str, body: Value) -> reqwest::RequestBuilder {
    client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(GATEWAY_KEY)
        .header("content-type", "application/json")
        .body(body.to_string())
}

fn openai_ok(content: &str) -> Value {
    json!({
        "id": "chatcmpl-network",
        "object": "chat.completion",
        "model": "m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
    })
}

#[tokio::test]
async fn explicit_http_proxy_is_used_with_basic_auth() {
    let captured = Arc::new(Mutex::new(Vec::<String>::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind proxy");
    let proxy_addr: SocketAddr = listener.local_addr().expect("proxy addr");
    let proxy_capture = captured.clone();
    let proxy_handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let capture = proxy_capture.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let read = stream.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                capture.lock().unwrap().push(request);
                let body = openai_ok("proxied").to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    let temp = TempDir::new("proxy");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.network.proxy = Some(format!(
        "http://proxyuser:proxypass@127.0.0.1:{}",
        proxy_addr.port()
    ));
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": "http://upstream.invalid/v1",
        "models": ["m"]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("proxy request");
    assert_eq!(response.status(), 200);
    let payload: Value = response.json().await.expect("json");
    assert_eq!(payload["choices"][0]["message"]["content"], "proxied");
    let requests = captured.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("POST http://upstream.invalid/v1/chat/completions HTTP/1.1"));
    assert!(
        requests[0]
            .to_ascii_lowercase()
            .contains("proxy-authorization: basic ")
    );
    proxy_handle.abort();
    let state = http
        .get(format!("{}/api/state", app.base))
        .bearer_auth(common::ADMIN_TOKEN)
        .send()
        .await
        .expect("state")
        .text()
        .await
        .expect("state text");
    assert!(!state.contains("proxypass"));
    assert!(!state.contains("proxyuser"));
}

#[allow(deprecated)]
async fn start_tls_upstream(
    cert_der: Vec<u8>,
    key_der: Vec<u8>,
) -> (u16, tokio::task::JoinHandle<()>) {
    use tokio_rustls::TlsAcceptor;
    use tokio_rustls::rustls::ServerConfig;
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

    let cert = CertificateDer::from(cert_der);
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key_der));
    let config = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("versions")
    .with_no_client_auth()
    .with_single_cert(vec![cert], key)
    .expect("server config");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind tls");
    let port = listener.local_addr().expect("addr").port();
    let handle = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(stream).await else {
                    return;
                };
                let mut buffer = vec![0u8; 4096];
                let _ = tls.read(&mut buffer).await;
                let body = openai_ok("tls-ok").to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = tls.write_all(response.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (port, handle)
}

#[tokio::test]
async fn custom_ca_is_trusted_and_untrusted_self_signed_tls_is_rejected() {
    let certified =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).expect("cert");
    let cert_pem = certified.cert.pem();
    let cert_der = certified.cert.der().to_vec();
    let key_der = certified.signing_key.serialize_der();
    let (port, tls_handle) = start_tls_upstream(cert_der, key_der).await;

    let temp = TempDir::new("tls-trusted");
    let ca_path = temp.write_file("custom-ca.pem", &cert_pem);
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.network.custom_ca_file = Some(ca_path);
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("https://127.0.0.1:{port}/v1"),
        "models": ["m"]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("tls request");
    assert_eq!(response.status(), 200);
    let payload: Value = response.json().await.expect("json");
    assert_eq!(payload["choices"][0]["message"]["content"], "tls-ok");

    let temp = TempDir::new("tls-untrusted");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("https://127.0.0.1:{port}/v1"),
        "models": ["m"]
    }]));
    let app = start_site(config, &temp).await;
    let response = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("untrusted request");
    assert_eq!(response.status(), 502);
    let payload: Value = response.json().await.expect("json");
    assert_eq!(payload["error"]["code"], "UPSTREAM_UNAVAILABLE");
    tls_handle.abort();
}

#[tokio::test]
async fn multiple_accounts_rotate_on_auth_failure_and_circuit_breaker_opens() {
    let keys = Arc::new(Mutex::new(Vec::<String>::new()));
    let keys_handler = keys.clone();
    let upstream = start_mock(Router::new().route(
        "/v1/chat/completions",
        post(move |headers: axum::http::HeaderMap| {
            let keys = keys_handler.clone();
            async move {
                let auth = headers
                    .get("authorization")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                keys.lock().unwrap().push(auth.clone());
                if auth.ends_with("second-account-key") {
                    (
                        axum::http::StatusCode::OK,
                        Json(openai_ok("second-account")),
                    )
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        Json(json!({"error": {"message": "bad key"}})),
                    )
                }
            }
        }),
    ))
    .await;
    let temp = TempDir::new("accounts");
    let first = temp.write_file("first.key", "first-account-key");
    let second = temp.write_file("second.key", "second-account-key");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.routing.max_attempts = 2;
    config.routing.failure_threshold = 5;
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["m"],
        "accounts": [
            {"id": "a", "weight": 1, "auth": {"key_file": first}},
            {"id": "b", "weight": 1, "auth": {"key_file": second}}
        ]
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let response = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("account request");
    assert_eq!(response.status(), 200);
    let payload: Value = response.json().await.expect("json");
    assert_eq!(
        payload["choices"][0]["message"]["content"],
        "second-account"
    );
    let seen = keys.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_ne!(seen[0], seen[1]);
    assert!(
        seen.iter()
            .any(|value| value.ends_with("second-account-key"))
    );

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_handler = hits.clone();
    let breaker = start_mock(Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let hits = hits_handler.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                (
                    axum::http::StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({"error": {"message": "down"}})),
                )
            }
        }),
    ))
    .await;
    let temp = TempDir::new("breaker");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.routing.max_attempts = 1;
    config.routing.failure_threshold = 1;
    config.routing.cooldown_ms = 60_000;
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", breaker.base),
        "models": ["m"]
    }]));
    let app = start_site(config, &temp).await;
    let first = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("first");
    assert_eq!(first.status(), 502);
    let second = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("second");
    assert_eq!(second.status(), 503);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let route = http
        .post(format!("{}/api/route-preview", app.base))
        .bearer_auth(common::ADMIN_TOKEN)
        .header("content-type", "application/json")
        .body(json!({"model": "m"}).to_string())
        .send()
        .await
        .expect("route preview")
        .json::<Value>()
        .await
        .expect("route json");
    assert_eq!(route["decision"], "deny");
    assert_eq!(route["reason"], "no-available-provider");
    let state: Value = http
        .get(format!("{}/api/state", app.base))
        .bearer_auth(common::ADMIN_TOKEN)
        .send()
        .await
        .expect("state")
        .json()
        .await
        .expect("state json");
    let upstream = &state["upstreams"][0];
    assert_eq!(upstream["health"], "degraded");
    assert!(upstream["cooldown_ms"].as_u64().unwrap_or(0) > 0);
}

#[tokio::test]
async fn rate_limit_prevents_extra_upstream_requests() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_handler = hits.clone();
    let upstream = start_mock(Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let hits = hits_handler.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                Json(openai_ok("ok"))
            }
        }),
    ))
    .await;
    let temp = TempDir::new("rate");
    let mut config = base_config(&temp);
    config.privacy.enabled = false;
    config.routing.max_attempts = 1;
    config.upstreams = upstreams_from(json!([{
        "id": "primary",
        "protocol": "openai",
        "base_url": format!("{}/v1", upstream.base),
        "models": ["m"],
        "rate_limit_rps": 0.1
    }]));
    let app = start_site(config, &temp).await;
    let http = client();
    let first = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("first");
    assert_eq!(first.status(), 200);
    let second = gateway_request(
        &http,
        &app.base,
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
    )
    .send()
    .await
    .expect("second");
    assert_eq!(second.status(), 502);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn structured_method_not_allowed_errors_are_protocol_specific() {
    let temp = TempDir::new("method");
    let app = start_site(base_config(&temp), &temp).await;
    let http = client();
    let openai = http
        .get(format!("{}/v1/chat/completions", app.base))
        .send()
        .await
        .expect("openai get");
    assert_eq!(openai.status(), 405);
    let payload: Value = openai.json().await.expect("json");
    assert_eq!(payload["error"]["code"], "METHOD_NOT_ALLOWED");
    let anthropic = http
        .get(format!("{}/v1/messages", app.base))
        .send()
        .await
        .expect("anthropic get");
    assert_eq!(anthropic.status(), 405);
    let payload: Value = anthropic.json().await.expect("json");
    assert_eq!(payload["type"], "error");
    let admin = http
        .put(format!("{}/api/session", app.base))
        .send()
        .await
        .expect("session put");
    assert_eq!(admin.status(), 405);
    let payload: Value = admin.json().await.expect("json");
    assert_eq!(payload["code"], "METHOD_NOT_ALLOWED");
    let headers = common::client()
        .get(format!("{}/healthz", app.base))
        .send()
        .await
        .expect("health")
        .headers()
        .clone();
    assert!(headers.contains_key("x-request-id"));
}
