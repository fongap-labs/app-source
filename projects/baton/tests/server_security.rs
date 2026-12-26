mod common;

use axum::http::header;
use common::{ADMIN_TOKEN, GATEWAY_KEY, TempDir, base_config, start_site};
use serde_json::{Value, json};

fn client() -> reqwest::Client {
    common::client()
}

#[test]
fn config_shape_and_defaults_are_stable() {
    let config = common::base_config(&TempDir::new("shape"));
    let normalized = config.normalized().expect("valid");
    assert!(normalized.privacy.enabled);
    assert_eq!(normalized.server.allowed_hosts.len(), 4);
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn admin_requires_authentication_and_csrf_for_cookie_mutations() {
    let temp = TempDir::new("admin-auth");
    let app = start_site(base_config(&temp), &temp).await;
    let http = client();
    let unauthorized = http
        .get(format!("{}/api/state", app.base))
        .send()
        .await
        .expect("send");
    assert_eq!(unauthorized.status(), 401);
    let payload: Value = unauthorized.json().await.expect("json");
    assert_eq!(payload["code"], "UNAUTHORIZED");
    assert!(payload["request_id"].as_str().is_some());

    let login = http
        .post(format!("{}/api/session", app.base))
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"token": ADMIN_TOKEN}).to_string())
        .send()
        .await
        .expect("login");
    assert_eq!(login.status(), 200);
    let cookie = login
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .expect("cookie")
        .to_string();
    assert!(cookie.starts_with("baton_session="));

    let state = http
        .get(format!("{}/api/state", app.base))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .expect("state");
    assert_eq!(state.status(), 200);
    let state_payload: Value = state.json().await.expect("state json");
    assert_eq!(state_payload["configured"], true);
    assert_eq!(state_payload["privacy"]["enabled"], true);
    let state_text = state_payload.to_string();
    assert!(!state_text.contains(ADMIN_TOKEN));
    assert!(!state_text.contains(GATEWAY_KEY));

    let mail_body = format!("mail a{}example.com", '@');
    let without_csrf = http
        .post(format!("{}/api/mask-preview", app.base))
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"text": mail_body}).to_string())
        .send()
        .await
        .expect("without csrf");
    assert_eq!(without_csrf.status(), 403);
    let csrf_payload: Value = without_csrf.json().await.expect("csrf json");
    assert_eq!(csrf_payload["code"], "CSRF_REQUIRED");

    let with_csrf = http
        .post(format!("{}/api/mask-preview", app.base))
        .header(header::COOKIE, &cookie)
        .header("x-baton-csrf", "1")
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"text": mail_body}).to_string())
        .send()
        .await
        .expect("with csrf");
    assert_eq!(with_csrf.status(), 200);
    let mask_payload: Value = with_csrf.json().await.expect("mask json");
    let address = format!("a{}example.com", '@');
    assert!(!mask_payload["masked"].as_str().unwrap().contains(&address));
    assert_eq!(mask_payload["stats"]["EMAIL"], 1);

    let bearer = http
        .post(format!("{}/api/route-preview", app.base))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"model": "missing-model"}).to_string())
        .send()
        .await
        .expect("bearer");
    assert_eq!(bearer.status(), 200);
    let route_payload: Value = bearer.json().await.expect("route");
    assert_eq!(route_payload["decision"], "deny");

    let wrong_login = http
        .post(format!("{}/api/session", app.base))
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"token": "wrong-token-value"}).to_string())
        .send()
        .await
        .expect("wrong login");
    assert_eq!(wrong_login.status(), 401);
}

#[tokio::test]
async fn host_and_origin_validation_reject_rebinding_and_cross_site() {
    let temp = TempDir::new("origin");
    let app = start_site(base_config(&temp), &temp).await;
    let http = client();
    let bad_host = http
        .get(format!("{}/healthz", app.base))
        .header(header::HOST, "evil.example")
        .send()
        .await
        .expect("bad host");
    assert_eq!(bad_host.status(), 403);
    let payload: Value = bad_host.json().await.expect("json");
    assert_eq!(payload["code"], "INVALID_HOST");

    let bad_origin = http
        .post(format!("{}/api/session", app.base))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, "http://evil.example")
        .body(json!({"token": ADMIN_TOKEN}).to_string())
        .send()
        .await
        .expect("bad origin");
    assert_eq!(bad_origin.status(), 403);

    let cross_site = http
        .get(format!("{}/api/state", app.base))
        .bearer_auth(ADMIN_TOKEN)
        .header("sec-fetch-site", "cross-site")
        .send()
        .await
        .expect("cross site");
    assert_eq!(cross_site.status(), 403);

    let health = http
        .get(format!("{}/healthz", app.base))
        .send()
        .await
        .expect("health");
    assert_eq!(health.status(), 200);
    let headers = health.headers();
    assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
    assert!(
        headers
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    assert!(headers.get("x-request-id").is_some());
}

#[tokio::test]
async fn gateway_authentication_is_separate_from_admin() {
    let temp = TempDir::new("gateway-auth");
    let mut config = base_config(&temp);
    config.upstreams.push(baton::config::UpstreamConfig {
        id: "primary".to_string(),
        display_name: None,
        protocol: baton::config::Protocol::Openai,
        base_url: Some("http://127.0.0.1:9/v1".to_string()),
        models: vec!["m".to_string()],
        model_map: Default::default(),
        priority: 10,
        weight: 1,
        enabled: true,
        health: baton::config::HealthStatus::Healthy,
        quota: None,
        timeout_ms: 1000,
        rate_limit_rps: None,
        auth: baton::config::AuthConfig::default(),
        headers: Default::default(),
        accounts: Vec::new(),
        legacy_headers: Default::default(),
    });
    let app = start_site(config, &temp).await;
    let http = client();
    let body = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]});
    let no_key = http
        .post(format!("{}/v1/chat/completions", app.base))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .expect("no key");
    assert_eq!(no_key.status(), 401);
    let error: Value = no_key.json().await.expect("error json");
    assert_eq!(error["error"]["code"], "UNAUTHORIZED");

    let admin_as_gateway = http
        .post(format!("{}/v1/chat/completions", app.base))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .expect("admin as gateway");
    assert_eq!(admin_as_gateway.status(), 401);

    let accepts_gateway_key = http
        .get(format!("{}/v1/models", app.base))
        .bearer_auth(GATEWAY_KEY)
        .send()
        .await
        .expect("models");
    assert_eq!(accepts_gateway_key.status(), 200);
    let models: Value = accepts_gateway_key.json().await.expect("models json");
    assert_eq!(models["object"], "list");

    let admin_no_auth = http
        .get(format!("{}/api/state", app.base))
        .bearer_auth(GATEWAY_KEY)
        .send()
        .await
        .expect("admin with gateway key");
    assert_eq!(admin_no_auth.status(), 401);
}

#[cfg(feature = "desktop-ui")]
#[tokio::test]
async fn desktop_client_is_required_and_browser_login_is_disabled() {
    let temp = TempDir::new("desktop-client-only");
    let app = start_site(base_config(&temp), &temp).await;
    let http = client();

    let browser_page = http
        .get(format!("{}/", app.base))
        .send()
        .await
        .expect("browser page");
    assert_eq!(browser_page.status(), 403);
    assert_eq!(
        browser_page.json::<Value>().await.expect("page error")["code"],
        "CLIENT_ONLY"
    );

    let guessed_page = http
        .get(format!("{}/?client_token=invalid", app.base))
        .send()
        .await
        .expect("page with invalid client token");
    assert_eq!(guessed_page.status(), 403);

    let client_page = http
        .get(format!(
            "{}/?client_token={}",
            app.base, app.state.client_token
        ))
        .send()
        .await
        .expect("client page");
    assert_eq!(client_page.status(), 200);
    let html = client_page.text().await.expect("client html");
    assert!(html.contains(&format!("client_token={}", app.state.client_token)));

    let browser_login = http
        .post(format!("{}/api/session", app.base))
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"token": ADMIN_TOKEN}).to_string())
        .send()
        .await
        .expect("browser login");
    assert_eq!(browser_login.status(), 403);
    assert_eq!(
        browser_login.json::<Value>().await.expect("login error")["code"],
        "CLIENT_ONLY"
    );

    let unauthorized = http
        .get(format!("{}/api/state", app.base))
        .send()
        .await
        .expect("unauthorized state");
    assert_eq!(unauthorized.status(), 401);
    let invalid_client = http
        .get(format!("{}/api/state", app.base))
        .header("x-baton-client", "invalid-client-token")
        .send()
        .await
        .expect("invalid client state");
    assert_eq!(invalid_client.status(), 401);

    let client_state = http
        .get(format!("{}/api/state", app.base))
        .header("x-baton-client", &app.state.client_token)
        .send()
        .await
        .expect("client state");
    assert_eq!(client_state.status(), 200);

    let missing_csrf = http
        .post(format!("{}/api/mask-preview", app.base))
        .header("x-baton-client", &app.state.client_token)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"text": "private@example.com"}).to_string())
        .send()
        .await
        .expect("client mutation without csrf");
    assert_eq!(missing_csrf.status(), 403);
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn session_status_and_config_api_are_bounded_and_backed_up() {
    let temp = TempDir::new("session-config");
    let site_temp_path = temp.path().join("config.json");
    let app = start_site(base_config(&temp), &temp).await;
    let http = client();
    let status = http
        .get(format!("{}/api/session", app.base))
        .send()
        .await
        .expect("session status")
        .json::<Value>()
        .await
        .expect("json");
    assert_eq!(status["authenticated"], false);
    let login = http
        .post(format!("{}/api/session", app.base))
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"token": ADMIN_TOKEN}).to_string())
        .send()
        .await
        .expect("login");
    let cookie = login
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .expect("cookie")
        .to_string();
    let status = http
        .get(format!("{}/api/session", app.base))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .expect("session status")
        .json::<Value>()
        .await
        .expect("json");
    assert_eq!(status["authenticated"], true);

    let mut config = serde_json::to_value(baton::config::Config::default()).unwrap();
    config["routing"]["max_attempts"] = json!(2);
    let saved = http
        .put(format!("{}/api/config", app.base))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(config.to_string())
        .send()
        .await
        .expect("save config");
    assert_eq!(saved.status(), 200);
    let payload: Value = saved.json().await.expect("save json");
    assert_eq!(payload["saved"], true);
    assert_eq!(payload["restartRequired"], true);
    assert!(site_temp_path.exists());
    let saved_text = std::fs::read_to_string(&site_temp_path).expect("saved file");
    assert!(!saved_text.contains("admin-token"));
    config["routing"]["max_attempts"] = json!(3);
    let saved_again = http
        .put(format!("{}/api/config", app.base))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(config.to_string())
        .send()
        .await
        .expect("save config again");
    assert_eq!(saved_again.status(), 200);
    assert!(temp.path().join("config.json.bak").exists());
    let invalid = http
        .put(format!("{}/api/config", app.base))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"schema_version": 1, "unknown": true}).to_string())
        .send()
        .await
        .expect("invalid config");
    assert_eq!(invalid.status(), 422);
    let invalid_payload: Value = invalid.json().await.expect("invalid json");
    assert_eq!(invalid_payload["code"], "INVALID_CONFIG");
}

#[tokio::test]
#[cfg(not(feature = "desktop-ui"))]
async fn static_console_is_served_with_csp_and_agent_config_uses_loopback() {
    let temp = TempDir::new("static");
    let app = start_site(base_config(&temp), &temp).await;
    let http = client();
    let index = http
        .get(format!("{}/", app.base))
        .send()
        .await
        .expect("index");
    assert_eq!(index.status(), 200);
    assert!(
        index
            .headers()
            .get(header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );
    let html = index.text().await.expect("html");
    assert!(html.contains("/app.js"));
    assert!(html.contains("/app.css"));
    let css = http
        .get(format!("{}/app.css", app.base))
        .send()
        .await
        .expect("css");
    assert_eq!(css.status(), 200);
    let css_text = css.text().await.expect("css text");
    assert!(css_text.contains("#2458CC"));
    let icon = http
        .get(format!("{}/icon.svg", app.base))
        .send()
        .await
        .expect("icon");
    assert_eq!(icon.status(), 200);
    let icon_text = icon.text().await.expect("icon text");
    assert!(icon_text.contains("#2458CC"));

    let agent = http
        .post(format!("{}/api/agent-config", app.base))
        .bearer_auth(ADMIN_TOKEN)
        .header(header::CONTENT_TYPE, "application/json")
        .body(json!({"protocol": "openai"}).to_string())
        .send()
        .await
        .expect("agent config");
    assert_eq!(agent.status(), 200);
    let payload: Value = agent.json().await.expect("agent json");
    assert_eq!(payload["env"]["OPENAI_API_KEY"], "baton-local");
    assert!(
        payload["env"]["OPENAI_BASE_URL"]
            .as_str()
            .unwrap()
            .starts_with(&app.base)
    );
}
