mod common;

use axum::Form;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{ADMIN_TOKEN, TempDir, base_config, client, start_mock, start_site};
use ring::signature::{EcdsaKeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn admin_post(base: &str, path: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(format!("{base}{path}"))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-baton-csrf", "1")
        .body(body.to_string())
}

fn sign_jwt(key: &Arc<EcdsaKeyPair>, claims: &Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256","kid":"test-key","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).unwrap());
    let message = format!("{header}.{payload}");
    let signature = key
        .sign(&ring::rand::SystemRandom::new(), message.as_bytes())
        .unwrap();
    format!("{message}.{}", URL_SAFE_NO_PAD.encode(signature.as_ref()))
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn siwc_oauth_login_models_inference_refresh_quota_and_logout() {
    const EMAIL: &str = concat!("demo", "@", "example.test");
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("warn"))
        .with_writer(std::io::stderr)
        .try_init();
    let key_pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let signing_key = Arc::new(
        EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_ASN1_SIGNING,
            &key_pair.serialize_der(),
            &ring::rand::SystemRandom::new(),
        )
        .unwrap(),
    );
    let spki = key_pair.public_key_raw();
    let point = &spki[spki.len() - 64..];
    let jwk = json!({
        "keys": [{
            "kid": "test-key",
            "kty": "EC",
            "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(&point[..32]),
            "y": URL_SAFE_NO_PAD.encode(&point[32..]),
        }]
    });
    let refresh_count = Arc::new(AtomicUsize::new(0));
    let refresh_mock = refresh_count.clone();
    let mock = start_mock(
        Router::new()
            .route("/.well-known/jwks.json", get(move || {
                let jwk = jwk.clone();
                async move { Json(jwk) }
            }))
            .route(
                "/oauth/token",
                post(move |Form(form): Form<HashMap<String, String>>| {
                    let refresh_mock = refresh_mock.clone();
                    let signing_key = signing_key.clone();
                    async move {
                        let grant = form.get("grant_type").map(String::as_str).unwrap_or("");
                        let client_id = form.get("client_id").cloned().unwrap_or_default();
                        let token_suffix = if grant == "refresh_token" {
                            let n = refresh_mock.fetch_add(1, Ordering::SeqCst) + 1;
                            format!("refreshed-{n}")
                        } else {
                            "initial".to_string()
                        };
                        let token_claims = json!({
                            "iss": "mock-issuer",
                            "aud": client_id,
                            "sub": "user-subject-123456",
                            "email": EMAIL,
                            "nonce": std::env::var("BATON_SIWC_TEST_NONCE").unwrap_or_default(),
                            "exp": (std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .as_secs()
                                + 3600) as u64,
                        });
                        let id_token = sign_jwt(&signing_key, &token_claims);
                        Json(json!({
                            "access_token": format!("access-{token_suffix}"),
                            "refresh_token": format!("refresh-{token_suffix}"),
                            "id_token": id_token,
                            "scope": "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct",
                            "expires_in": 3600,
                        }))
                    }
                }),
            )
            .route(
                "/v1/models",
                get(|headers: header::HeaderMap| async move {
                    let auth = headers
                        .get(header::AUTHORIZATION)
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or("");
                    if !auth.starts_with("Bearer access-") {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    Json(json!({
                        "models": [
                            {"slug": "gpt-6.1-sol", "visibility": "list", "display_name": "GPT 6.1"},
                            {"slug": "hidden-model", "visibility": "none"}
                        ]
                    }))
                    .into_response()
                }),
            )
            .route(
                "/v1/responses",
                post(|headers: header::HeaderMap, Json(body): Json<Value>| async move {
                    let auth = headers
                        .get(header::AUTHORIZATION)
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or("");
                    if !auth.starts_with("Bearer access-") {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    assert_eq!(body["store"], false);
                    assert_eq!(body["stream"], true);
                    let mut sse = String::new();
                    sse.push_str("data: {\"type\":\"response.output_text.delta\",\"delta\":\"hello from chatgpt\"}\n\n");
                    sse.push_str("data: {\"type\":\"response.completed\"}\n\n");
                    ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
                }),
            ),
    )
    .await;

    let callback_port = free_port();
    let base_url = mock.base.clone();
    unsafe {
        std::env::set_var("BATON_SIWC_AUTHORIZE_URL", format!("{base_url}/oauth/authorize"));
        std::env::set_var("BATON_SIWC_TOKEN_URL", format!("{base_url}/oauth/token"));
        std::env::set_var("BATON_SIWC_JWKS_URL", format!("{base_url}/.well-known/jwks.json"));
        std::env::set_var("BATON_SIWC_API_BASE", format!("{base_url}/v1"));
        std::env::set_var("BATON_SIWC_RESOURCE", format!("{base_url}/v1"));
        std::env::set_var("BATON_SIWC_ISSUER", "mock-issuer");
        std::env::set_var("BATON_SIWC_CALLBACK_PORT", callback_port.to_string());
    }

    let temp = TempDir::new("siwc-e2e");
    let app = start_site(base_config(&temp), &temp).await;
    let admin_base = &app.base;

    let providers: Value = client()
        .get(format!("{admin_base}/api/subscriptions/providers"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(providers["providers"][0]["id"], "chatgpt-siwc");
    assert_eq!(providers["providers"][0]["status"], "PASS");

    let start: Value = admin_post(admin_base, "/api/subscriptions/login/start", json!({"provider": "chatgpt-siwc"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let login_id = start["loginId"]
        .as_str()
        .unwrap_or_else(|| panic!("login start failed: {start}"))
        .to_string();
    let authorize_url = start["authorizeUrl"].as_str().unwrap();
    assert!(authorize_url.contains("client_id=dynamic_agent_client"));
    assert!(authorize_url.contains("ext_agent_host_id=urn%3Auuid%3A"));
    assert!(authorize_url.contains("chatgpt.tokens.use.direct"));
    let query: HashMap<String, String> = url::form_urlencoded::parse(
        authorize_url.split('?').nth(1).unwrap().as_bytes(),
    )
    .into_owned()
    .collect();
    let nonce = query.get("nonce").unwrap().clone();
    let redirect_uri = query.get("redirect_uri").unwrap().clone();
    let state = query.get("state").unwrap().clone();

    // Simulate browser callback with the nonce the test controls by patching the token endpoint claim via env.
    unsafe { std::env::set_var("BATON_SIWC_TEST_NONCE", &nonce) };
    let callback = client()
        .get(format!("{redirect_uri}?code=auth-code&state={state}&client_id=oaiapp_test_client"))
        .send()
        .await
        .unwrap();
    assert_eq!(callback.status(), 200);

    let status: Value = client()
        .get(format!("{admin_base}/api/subscriptions/login/status?loginId={login_id}"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["state"], "success", "status payload: {status}");
    let account_id = status["account_id"].as_str().unwrap().to_string();

    let subscriptions: Value = client()
        .get(format!("{admin_base}/api/subscriptions"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(subscriptions["subscriptions"].as_array().unwrap().len(), 1);
    assert_eq!(subscriptions["subscriptions"][0]["email"], EMAIL);

    let inference: Value = admin_post(
        admin_base,
        &format!("/api/subscriptions/{account_id}/send-request"),
        json!({"model": "gpt-6.1-sol", "prompt": "ping"}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(inference["completed"], true);
    assert_eq!(inference["text"], "hello from chatgpt");

    let quota: Value = admin_post(
        admin_base,
        &format!("/api/subscriptions/{account_id}/quota"),
        json!({}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(quota["available"], false);
    assert_eq!(quota["message"], "暂不可用");

    let refreshed: Value = admin_post(
        admin_base,
        &format!("/api/subscriptions/{account_id}/refresh"),
        json!({}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(refreshed["refreshed"], true);
    assert_eq!(refresh_count.load(Ordering::SeqCst), 1);

    let logout = admin_post(
        admin_base,
        &format!("/api/subscriptions/{account_id}/logout"),
        json!({}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(logout.status(), 200);
    let after: Value = client()
        .get(format!("{admin_base}/api/subscriptions"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after["subscriptions"].as_array().unwrap().len(), 0);
}
