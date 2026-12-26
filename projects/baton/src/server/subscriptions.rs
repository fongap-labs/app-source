use crate::app::{AppState, RequestId};
use crate::config::{
    AuthConfig, Config, HealthStatus, Protocol, SubscriptionAccountConfig, UpstreamConfig,
    resolve_keyring_secret,
};
use crate::core::subscription::{
    LoginStatus, QuotaInfo, SIWC_PROVIDER, SubscriptionEndpoints, SubscriptionInfo,
    SubscriptionOperation, upstream_id,
};
use crate::server::admin::{commit_config, parse_admin_json};
use crate::server::providers::saved_config;
use crate::server::errors::simple_error;
use axum::body::Body;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::watch;

#[derive(Clone)]
struct CallbackContext {
    state: Arc<AppState>,
    shutdown: watch::Sender<bool>,
}

pub async fn providers_handler() -> Response {
    axum::Json(json!({
        "providers": [
            {
                "id": SIWC_PROVIDER,
                "name": "ChatGPT",
                "status": "PASS",
                "auth": "OAuth 2.0 PKCE (Sign in with ChatGPT)",
                "refresh": "refresh_token",
                "quota": "UNAVAILABLE",
            },
            {"id": "codex-cli", "name": "Codex CLI", "status": "BLOCKED", "reason": "private backend protocol"},
            {"id": "claude-code", "name": "Claude", "status": "BLOCKED", "reason": "third-party browser OAuth registration unavailable"},
            {"id": "gemini-cli", "name": "Gemini", "status": "BLOCKED", "reason": "Google OAuth client registration unavailable"},
            {"id": "github-copilot", "name": "GitHub Copilot", "status": "BLOCKED", "reason": "client registration and usage scope unverified"}
        ]
    }))
    .into_response()
}

pub async fn login_start(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let provider = value
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or(SIWC_PROVIDER);
    let start = match state.subscriptions.login_start(provider, &state.data_dir) {
        Ok(start) => start,
        Err(error) => {
            return simple_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                error.code(),
                &request_id.0,
            );
        }
    };
    let port = crate::core::subscription::callback_port();
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => listener,
        Err(error) => {
            let _ = state.subscriptions.cancel(&start.login_id);
            return (
                StatusCode::CONFLICT,
                axum::Json(json!({
                    "code": "CALLBACK_PORT_UNAVAILABLE",
                    "message": format!("Unable to listen on 127.0.0.1:{port}: {error}"),
                    "request_id": request_id.0,
                })),
            )
                .into_response();
        }
    };
    let (shutdown, mut shutdown_rx) = watch::channel(false);
    let context = CallbackContext {
        state: state.clone(),
        shutdown: shutdown.clone(),
    };
    let app = axum::Router::new()
        .route("/auth/callback", axum::routing::get(callback_handler))
        .with_state(context);
    let shutdown_watchdog = shutdown.clone();
    let state_watchdog = state.clone();
    let login_id_watchdog = start.login_id.clone();
    tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(600);
        loop {
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if !matches!(
                state_watchdog.subscriptions.login_status(&login_id_watchdog),
                Ok(LoginStatus::Pending)
            ) {
                break;
            }
        }
        let _ = shutdown_watchdog.send(true);
    });
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.changed().await;
            })
            .await;
    });
    axum::Json(start).into_response()
}

async fn callback_handler(
    State(context): State<CallbackContext>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let status = context
        .state
        .subscriptions
        .handle_callback(
            params.get("state").map(String::as_str).unwrap_or(""),
            params.get("code").map(String::as_str),
            params.get("client_id").map(String::as_str),
            params.get("error").map(String::as_str),
            &context.state.data_dir,
            context.state.runtime().transport.client(),
        )
        .await;
    if let LoginStatus::Success { account_id, email } = &status {
        register_subscription(&context.state, account_id, email.as_deref()).await;
    }
    let _ = context.shutdown.send(true);
    let (title, body) = match status {
        LoginStatus::Success { email, .. } => (
            "Baton 登录成功",
            format!("已登录账号 {}，可以关闭此页面并返回 Baton。", email.unwrap_or_else(|| "ChatGPT".to_string())),
        ),
        LoginStatus::Cancelled => ("Baton 登录已取消", "用户取消了授权。".to_string()),
        LoginStatus::Failed { code, message } => ("Baton 登录失败", format!("{code}: {message}")),
        LoginStatus::Pending => ("Baton 授权处理中", "请稍候。".to_string()),
    };
    let title = escape_html(title);
    let body = escape_html(&body);
    let html = format!(
        "<!doctype html><html lang=\"zh-CN\"><meta charset=\"utf-8\"><title>{title}</title><body style=\"font-family:system-ui;padding:2rem\"><h1>{title}</h1><p>{body}</p></body></html>"
    );
    let mut response = Html(html).into_response();
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'"),
    );
    response
}

async fn register_subscription(state: &Arc<AppState>, account_id: &str, email: Option<&str>) {
    let runtime = state.runtime();
    let mut config = match &state.config_path {
        Some(path) if path.exists() => Config::load_from_path(path).unwrap_or_else(|_| runtime.config.clone()),
        _ => runtime.config.clone(),
    };
    let up_id = upstream_id(account_id);
    let endpoints = SubscriptionEndpoints::default();
    let models = match state
        .subscriptions
        .list_models(account_id, &state.data_dir, runtime.transport.client())
        .await
    {
        Ok(models) if !models.is_empty() => models,
        _ => {
            let mut config = saved_config(&state);
            let account = SubscriptionAccountConfig {
                id: account_id.to_string(),
                provider: SIWC_PROVIDER.to_string(),
                email: email.map(ToString::to_string),
                upstream_id: upstream_id(account_id),
                enabled: false,
            };
            if let Some(existing) = config.subscriptions.iter_mut().find(|item| item.id == account_id) {
                *existing = account;
            } else {
                config.subscriptions.push(account);
            }
            let _ = commit_config(state, config, None, "");
            return;
        }
    };
    let auth = match resolve_keyring_secret("baton", &format!("upstream:{up_id}")) {
        Ok(_) => AuthConfig {
            keyring_service: Some("baton".to_string()),
            keyring_account: Some(format!("upstream:{up_id}")),
            ..AuthConfig::default()
        },
        Err(_) => AuthConfig {
            key_file: Some(state.data_dir.join("subscriptions").join(format!("{up_id}.token"))),
            ..AuthConfig::default()
        },
    };
    let upstream = UpstreamConfig {
        id: up_id.clone(),
        display_name: Some(email.unwrap_or("ChatGPT").to_string()),
        protocol: Protocol::Openai,
        base_url: Some(endpoints.api_base.clone()),
        models,
        model_map: BTreeMap::new(),
        priority: 10,
        weight: 1,
        enabled: true,
        health: HealthStatus::Healthy,
        quota: None,
        timeout_ms: 60_000,
        rate_limit_rps: None,
        auth,
        headers: BTreeMap::new(),
        accounts: Vec::new(),
        legacy_headers: BTreeMap::new(),
    };
    if let Some(existing) = config.upstreams.iter_mut().find(|item| item.id == up_id) {
        *existing = upstream;
    } else {
        config.upstreams.push(upstream);
    }
    let account = SubscriptionAccountConfig {
        id: account_id.to_string(),
        provider: SIWC_PROVIDER.to_string(),
        email: email.map(ToString::to_string),
        upstream_id: up_id,
        enabled: true,
    };
    if let Some(existing) = config.subscriptions.iter_mut().find(|item| item.id == account_id) {
        *existing = account;
    } else {
        config.subscriptions.push(account);
    }
    let _ = commit_config(state, config, None, "");
}

pub async fn login_status(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(login_id) = params.get("loginId") else {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_REQUEST", "");
    };
    match state.subscriptions.login_status(login_id) {
        Ok(status) => axum::Json(status).into_response(),
        Err(error) => simple_error(StatusCode::NOT_FOUND, error.code(), ""),
    }
}

pub async fn login_cancel(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let Some(login_id) = value.get("loginId").and_then(Value::as_str) else {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_REQUEST", &request_id.0);
    };
    match state.subscriptions.cancel(login_id) {
        Ok(()) => axum::Json(json!({"cancelled": true})).into_response(),
        Err(error) => simple_error(StatusCode::NOT_FOUND, error.code(), &request_id.0),
    }
}

pub async fn list_subscriptions(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let runtime = state.runtime();
    let config = match &state.config_path {
        Some(path) if path.exists() => Config::load_from_path(path).unwrap_or_else(|_| runtime.config.clone()),
        _ => runtime.config.clone(),
    };
    let items = config
        .subscriptions
        .iter()
        .map(|account| {
            let models = config
                .upstreams
                .iter()
                .find(|upstream| upstream.id == account.upstream_id)
                .map(|upstream| upstream.models.clone())
                .unwrap_or_default();
            SubscriptionInfo {
                account_id: account.id.clone(),
                provider: account.provider.clone(),
                email: account.email.clone(),
                subject: "***".to_string(),
                status: if account.enabled { "active" } else { "disabled" }.to_string(),
                scopes: Vec::new(),
                expires_at_ms: 0,
                updated_at_ms: 0,
                models,
                quota: QuotaInfo::default(),
            }
        })
        .collect::<Vec<_>>();
    axum::Json(json!({"subscriptions": items})).into_response()
}

fn subscription_error(error: crate::core::subscription::SubError, request_id: &str) -> Response {
    let status = match error {
        crate::core::subscription::SubError::LoginNotFound
        | crate::core::subscription::SubError::CredentialMissing(_) => StatusCode::NOT_FOUND,
        crate::core::subscription::SubError::UnsupportedProvider(_) => StatusCode::UNPROCESSABLE_ENTITY,
        _ => StatusCode::BAD_GATEWAY,
    };
    (status, axum::Json(json!({
        "code": error.code(),
        "message": error.message(),
        "request_id": request_id,
    })))
        .into_response()
}

pub async fn subscription_action(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path((id, action)): Path<(String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let saved = saved_config(&state);
    if !saved.subscriptions.iter().any(|account| account.id == id) {
        return simple_error(StatusCode::NOT_FOUND, "SUBSCRIPTION_NOT_FOUND", &request_id.0);
    }
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let runtime = state.runtime();
    let http = runtime.transport.client();
    let manager = state.subscriptions.clone();
    let data_dir = state.data_dir.clone();
    let operation = match action.as_str() {
        "validate" => SubscriptionOperation::Validate,
        "refresh" => SubscriptionOperation::Refresh,
        "models" => SubscriptionOperation::ListModels,
        "quota" => SubscriptionOperation::GetQuota,
        "send-request" => SubscriptionOperation::SendRequest,
        "logout" => SubscriptionOperation::Logout,
        _ => return simple_error(StatusCode::NOT_FOUND, "NOT_FOUND", &request_id.0),
    };
    let result: Result<Value, crate::core::subscription::SubError> = match operation {
        SubscriptionOperation::Validate => manager
            .validate(&id, &data_dir, http)
            .await
            .map(|info| serde_json::to_value(info).unwrap_or_default()),
        SubscriptionOperation::Refresh => manager
            .refresh(&id, &data_dir, http)
            .await
            .map(|credential| json!({"refreshed": true, "expiresAtMs": credential.expires_at_ms})),
        SubscriptionOperation::ListModels => manager
            .list_models(&id, &data_dir, http)
            .await
            .map(|models| json!({"models": models})),
        SubscriptionOperation::GetQuota => Ok(json!(manager.get_quota(&id))),
        SubscriptionOperation::SendRequest => {
            let model = value.get("model").and_then(Value::as_str).unwrap_or("");
            let prompt = value.get("prompt").and_then(Value::as_str).unwrap_or("Say hello");
            manager
                .send_request(&id, model, prompt, &data_dir, http)
                .await
        }
        SubscriptionOperation::Logout => match manager.logout(&id, &data_dir) {
            Ok(()) => {
                remove_subscription(&state, &id);
                Ok(json!({"loggedOut": true}))
            }
            Err(error) => Err(error),
        },
        _ => Ok(json!({})),
    };
    match result {
        Ok(payload) => axum::Json(payload).into_response(),
        Err(error) => subscription_error(error, &request_id.0),
    }
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn remove_subscription(state: &Arc<AppState>, id: &str) {
    let runtime = state.runtime();
    let mut config = match &state.config_path {
        Some(path) if path.exists() => Config::load_from_path(path).unwrap_or_else(|_| runtime.config.clone()),
        _ => runtime.config.clone(),
    };
    if let Some(account) = config.subscriptions.iter().find(|item| item.id == id) {
        let upstream_id = account.upstream_id.clone();
        config.subscriptions.retain(|item| item.id != id);
        config.upstreams.retain(|item| item.id != upstream_id);
        let _ = commit_config(state, config, None, "");
    }
}
