use crate::app::{AppState, RequestId, random_hex};
use crate::config::{
    AuthConfig, Config, HealthStatus, Protocol, UpstreamConfig,
    credential::{delete_keyring_secret, set_keyring_secret},
    normalize_base_url, resolve_auth_secret, validate_identifier,
};
use crate::server::admin::{commit_config, parse_admin_json};
use crate::server::body::{BodyError, is_json_content_type, read_limited};
use crate::server::errors::simple_error;
use axum::body::Body;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::warn;

const KEYRING_SERVICE: &str = "baton";

pub async fn presets_handler() -> Response {
    axum::Json(json!({"presets": crate::config::presets::presets()})).into_response()
}

pub async fn providers_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let runtime = state.runtime();
    let upstreams = state
        .router
        .upstream_health_snapshot(&runtime.config, Instant::now())
        .into_iter()
        .map(|snapshot| {
            let mut entry = serde_json::to_value(snapshot).unwrap_or_else(|_| json!({}));
            if let Some(upstream) = runtime
                .config
                .upstreams
                .iter()
                .find(|item| item.id == entry["id"].as_str().unwrap_or_default())
            {
                entry["displayName"] =
                    json!(upstream.display_name.clone().unwrap_or_else(|| upstream.id.clone()));
                entry["hasKey"] = json!(crate::config::auth_has_secret(&upstream.auth)
                    || crate::config::auth_has_secret(
                        &upstream
                            .accounts
                            .first()
                            .map(|account| account.auth.clone())
                            .unwrap_or_default(),
                    ));
                entry["keyRef"] = json!(key_reference(&upstream.auth));
                entry["defaultModel"] = json!(upstream.default_model());
            }
            entry
        })
        .collect::<Vec<_>>();
    axum::Json(json!({"providers": upstreams})).into_response()
}

fn key_reference(auth: &AuthConfig) -> Option<&'static str> {
    if auth.keyring_service.is_some() && auth.keyring_account.is_some() {
        Some("keyring")
    } else if auth.key_file.is_some() {
        Some("file")
    } else if auth.key_env.is_some() {
        Some("env")
    } else {
        None
    }
}

pub(crate) fn saved_config(state: &AppState) -> Config {
    match &state.config_path {
        Some(path) if path.exists() => Config::load_from_path(path).unwrap_or_else(|_| state.runtime().config.clone()),
        _ => state.runtime().config.clone(),
    }
}

fn error_response(status: StatusCode, code: &str, detail: Value, request_id: &str) -> Response {
    (status, axum::Json(json!({"code": code, "error": detail, "request_id": request_id})))
        .into_response()
}

fn field_error(code: &'static str, path: &str, message: &str, request_id: &str) -> Response {
    error_response(
        StatusCode::UNPROCESSABLE_ENTITY,
        "INVALID_PROVIDER",
        json!({"code": code, "path": path, "message": message}),
        request_id,
    )
}

fn parse_protocol(value: Option<&str>) -> Result<Protocol, &'static str> {
    match value.unwrap_or("openai").to_ascii_lowercase().as_str() {
        "openai" => Ok(Protocol::Openai),
        "anthropic" => Ok(Protocol::Anthropic),
        "gemini" => Ok(Protocol::Gemini),
        _ => Err("unsupported protocol"),
    }
}

fn parse_string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| entry.as_str().map(str::trim))
                .filter(|entry| !entry.is_empty())
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

fn build_upstream(
    value: &Value,
    existing: Option<&UpstreamConfig>,
    persist_secret: bool,
    request_id: &str,
) -> Result<UpstreamConfig, Response> {
    let id = value
        .get("id")
        .or_else(|| value.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("custom-{}", random_hex(3)));
    if let Err(error) = validate_identifier(&id, "id") {
        return Err(field_error(error.code, error.path.as_str(), error.message.as_str(), request_id));
    }
    let protocol = match parse_protocol(value.get("protocol").and_then(Value::as_str)) {
        Ok(protocol) => protocol,
        Err(message) => return Err(field_error("INVALID_PROTOCOL", "protocol", message, request_id)),
    };
    let base_url = value
        .get("baseUrl")
        .or_else(|| value.get("base_url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty());
    let base_url = match base_url {
        Some(url) => match normalize_base_url(url, "baseUrl") {
            Ok(normalized) => Some(normalized),
            Err(error) => {
                return Err(field_error(error.code, error.path.as_str(), error.message.as_str(), request_id));
            }
        },
        None => existing.and_then(|item| item.base_url.clone()),
    };
    if base_url.is_none() {
        return Err(field_error("BASE_URL_REQUIRED", "baseUrl", "base URL is required", request_id));
    }
    let mut models = parse_string_list(value.get("models"));
    if models.is_empty() {
        models = existing.map(|item| item.models.clone()).unwrap_or_default();
    }
    if models.is_empty() {
        models.push("*".to_string());
    }
    let default_model = value
        .get("defaultModel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty());
    if let Some(model) = default_model {
        if !models.contains(&model.to_string()) {
            models.push(model.to_string());
        }
    }
    let priority = value
        .get("priority")
        .and_then(Value::as_u64)
        .and_then(|number| u32::try_from(number).ok())
        .unwrap_or_else(|| existing.map(|item| item.priority).unwrap_or(100));
    let weight = value
        .get("weight")
        .and_then(Value::as_u64)
        .and_then(|number| u32::try_from(number).ok())
        .unwrap_or_else(|| existing.map(|item| item.weight).unwrap_or(1));
    let enabled = value
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| existing.map(|item| item.enabled).unwrap_or(true));
    let timeout_ms = value
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| existing.map(|item| item.timeout_ms).unwrap_or(30_000))
        .clamp(500, 600_000);
    let display_name = value
        .get("displayName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(ToString::to_string)
        .or_else(|| existing.and_then(|item| item.display_name.clone()));

    let auth = resolve_auth(value, existing, &id, persist_secret, request_id)?;
    Ok(UpstreamConfig {
        id,
        display_name,
        protocol,
        base_url,
        models,
        model_map: existing.map(|item| item.model_map.clone()).unwrap_or_default(),
        priority,
        weight,
        enabled,
        health: HealthStatus::Healthy,
        quota: existing.and_then(|item| item.quota),
        timeout_ms,
        rate_limit_rps: existing.and_then(|item| item.rate_limit_rps),
        auth,
        headers: existing.map(|item| item.headers.clone()).unwrap_or_default(),
        accounts: existing.map(|item| item.accounts.clone()).unwrap_or_default(),
        legacy_headers: existing.map(|item| item.legacy_headers.clone()).unwrap_or_default(),
    })
}

fn resolve_auth(
    value: &Value,
    existing: Option<&UpstreamConfig>,
    id: &str,
    persist_secret: bool,
    request_id: &str,
) -> Result<AuthConfig, Response> {
    let api_key = value
        .get("apiKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty());
    if let Some(secret) = api_key {
        if !persist_secret {
            return Ok(AuthConfig::default());
        }
        let account = format!("upstream:{id}");
        if let Err(error) = set_keyring_secret(KEYRING_SERVICE, &account, secret) {
            return Err(error_response(
                StatusCode::UNPROCESSABLE_ENTITY,
                "KEYRING_UNAVAILABLE",
                json!({
                    "code": "KEYRING_UNAVAILABLE",
                    "message": format!("{error}; use key_env or key_file on Docker"),
                }),
                request_id,
            ));
        }
        return Ok(AuthConfig {
            keyring_service: Some(KEYRING_SERVICE.to_string()),
            keyring_account: Some(account),
            ..AuthConfig::default()
        });
    }
    let key_env = value
        .get("keyEnv")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty());
    if let Some(name) = key_env {
        if let Err(error) = crate::config::validate_optional_env(Some(name), "keyEnv") {
            return Err(field_error(error.code, error.path.as_str(), error.message.as_str(), request_id));
        }
        return Ok(AuthConfig {
            key_env: Some(name.to_string()),
            ..AuthConfig::default()
        });
    }
    let key_file = value
        .get("keyFile")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty());
    if let Some(path) = key_file {
        return Ok(AuthConfig {
            key_file: Some(std::path::PathBuf::from(path)),
            ..AuthConfig::default()
        });
    }
    let keyring_service = value
        .get("keyringService")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty());
    let keyring_account = value
        .get("keyringAccount")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty());
    if let (Some(service), Some(account)) = (keyring_service, keyring_account) {
        if let Err(error) = crate::config::validate_keyring_pair(Some(service), Some(account), "auth") {
            return Err(field_error(error.code, error.path.as_str(), error.message.as_str(), request_id));
        }
        return Ok(AuthConfig {
            keyring_service: Some(service.to_string()),
            keyring_account: Some(account.to_string()),
            ..AuthConfig::default()
        });
    }
    Ok(existing.map(|item| item.auth.clone()).unwrap_or_default())
}

pub async fn provider_create(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let upstream = match build_upstream(&value, None, true, &request_id.0) {
        Ok(upstream) => upstream,
        Err(response) => return response,
    };
    let mut config = saved_config(&state);
    if config.upstreams.iter().any(|item| item.id == upstream.id) {
        return simple_error(StatusCode::CONFLICT, "PROVIDER_EXISTS", &request_id.0);
    }
    config.upstreams.push(upstream);
    commit_or_error(&state, config, &headers, &value, &request_id.0)
}

pub async fn provider_update(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let mut config = saved_config(&state);
    let Some(index) = config.upstreams.iter().position(|item| item.id == id) else {
        return simple_error(StatusCode::NOT_FOUND, "PROVIDER_NOT_FOUND", &request_id.0);
    };
    let upstream = match build_upstream(&value, Some(&config.upstreams[index]), true, &request_id.0) {
        Ok(upstream) => upstream,
        Err(response) => return response,
    };
    config.upstreams[index] = upstream;
    commit_or_error(&state, config, &headers, &value, &request_id.0)
}

pub async fn provider_delete(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Response {
    let mut config = saved_config(&state);
    let Some(index) = config.upstreams.iter().position(|item| item.id == id) else {
        return simple_error(StatusCode::NOT_FOUND, "PROVIDER_NOT_FOUND", &request_id.0);
    };
    let upstream = config.upstreams.remove(index);
    delete_credential(&upstream.auth);
    let empty = Value::Null;
    commit_or_error(&state, config, &HeaderMap::new(), &empty, &request_id.0)
}

pub async fn provider_delete_key(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Response {
    let mut config = saved_config(&state);
    let Some(upstream) = config.upstreams.iter_mut().find(|item| item.id == id) else {
        return simple_error(StatusCode::NOT_FOUND, "PROVIDER_NOT_FOUND", &request_id.0);
    };
    delete_credential(&upstream.auth);
    upstream.auth = AuthConfig::default();
    let empty = Value::Null;
    commit_or_error(&state, config, &HeaderMap::new(), &empty, &request_id.0)
}

pub async fn provider_duplicate(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let new_id = value
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .unwrap_or("copy");
    if let Err(error) = validate_identifier(new_id, "id") {
        return field_error(error.code, error.path.as_str(), error.message.as_str(), &request_id.0);
    }
    let mut config = saved_config(&state);
    let Some(mut upstream) = config.upstreams.iter().find(|item| item.id == id).cloned() else {
        return simple_error(StatusCode::NOT_FOUND, "PROVIDER_NOT_FOUND", &request_id.0);
    };
    if config.upstreams.iter().any(|item| item.id == new_id) {
        return simple_error(StatusCode::CONFLICT, "PROVIDER_EXISTS", &request_id.0);
    }
    let secret = resolve_auth_secret(&upstream.auth).ok().flatten();
    upstream.id = new_id.to_string();
    upstream.display_name = Some(format!(
        "{} (copy)",
        upstream.display_name.clone().unwrap_or_else(|| id.clone())
    ));
    upstream.auth = AuthConfig::default();
    if let Some(secret) = secret {
        let account = format!("upstream:{new_id}");
        if set_keyring_secret(KEYRING_SERVICE, &account, &secret).is_ok() {
            upstream.auth = AuthConfig {
                keyring_service: Some(KEYRING_SERVICE.to_string()),
                keyring_account: Some(account),
                ..AuthConfig::default()
            };
        }
    }
    config.upstreams.push(upstream);
    commit_or_error(&state, config, &headers, &value, &request_id.0)
}

pub async fn provider_test(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match read_admin_json(&state, &headers, body, &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let upstream = match build_upstream(&value, None, false, &request_id.0) {
        Ok(upstream) => upstream,
        Err(response) => return response,
    };
    test_upstream(&state, &upstream, &value).await
}

pub async fn provider_test_saved(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match read_admin_json(&state, &headers, body, &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let config = saved_config(&state);
    let Some(upstream) = config.upstreams.iter().find(|item| item.id == id) else {
        return simple_error(StatusCode::NOT_FOUND, "PROVIDER_NOT_FOUND", &request_id.0);
    };
    test_upstream(&state, upstream, &value).await
}

async fn read_admin_json(
    state: &AppState,
    headers: &HeaderMap,
    body: Body,
    request_id: &str,
) -> Result<Value, Response> {
    if !is_json_content_type(headers) {
        return Err(simple_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "UNSUPPORTED_MEDIA_TYPE",
            request_id,
        ));
    }
    let raw = match read_limited(body, state.max_request_bytes()).await {
        Ok(bytes) => bytes,
        Err(BodyError::TooLarge) => {
            return Err(simple_error(StatusCode::PAYLOAD_TOO_LARGE, "PAYLOAD_TOO_LARGE", request_id));
        }
        Err(BodyError::ReadFailed) => {
            return Err(simple_error(StatusCode::BAD_REQUEST, "INVALID_REQUEST", request_id));
        }
    };
    if raw.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&raw)
        .map_err(|_| simple_error(StatusCode::BAD_REQUEST, "INVALID_JSON", request_id))
}

fn commit_or_error(
    state: &Arc<AppState>,
    config: Config,
    headers: &HeaderMap,
    value: &Value,
    request_id: &str,
) -> Response {
    let base_revision = headers
        .get("if-match")
        .and_then(|entry| entry.to_str().ok())
        .and_then(|entry| entry.trim().trim_matches('"').parse::<u64>().ok())
        .or_else(|| value.get("baseRevision").and_then(Value::as_u64))
        .or_else(|| headers.get("x-baton-base-revision").and_then(|entry| entry.to_str().ok()).and_then(|entry| entry.parse::<u64>().ok()));
    match commit_config(state, config, base_revision, request_id) {
        Ok(payload) => axum::Json(payload).into_response(),
        Err((status, payload)) => (status, axum::Json(payload)).into_response(),
    }
}

fn delete_credential(auth: &AuthConfig) {
    if let (Some(service), Some(account)) = (
        auth.keyring_service.as_deref(),
        auth.keyring_account.as_deref(),
    ) {
        if let Err(error) = delete_keyring_secret(service, account) {
            warn!(%error, "failed to delete keyring credential");
        }
    }
}

fn redact(secret: Option<&str>, message: &str) -> String {
    match secret {
        Some(secret) if !secret.is_empty() => {
            let encoded: String =
                url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
            message
                .replace(secret, "[REDACTED]")
                .replace(&encoded, "[REDACTED]")
        }
        _ => message.to_string(),
    }
}

fn classify_status(status: u16, models: &[String]) -> (&'static str, &'static str) {
    match status {
        200 => {
            if models.is_empty() {
                ("NO_MODELS", "Upstream responded but no models are available.")
            } else {
                ("OK", "Connection succeeded.")
            }
        }
        401 | 403 => ("AUTH_FAILED", "Authentication failed; check the API key or account permissions."),
        402 => ("INSUFFICIENT_QUOTA", "Upstream quota or balance is insufficient."),
        404 => ("ENDPOINT_NOT_FOUND", "Base URL is invalid or model listing is not supported."),
        408 | 504 => ("TIMEOUT", "Upstream request timed out."),
        429 => ("RATE_LIMITED", "Upstream rate limit reached; retry later."),
        500..=599 => ("UPSTREAM_ERROR", "Upstream service returned a server error."),
        _ => ("UPSTREAM_ERROR", "Upstream returned an unexpected response."),
    }
}

pub(crate) async fn test_upstream(
    state: &Arc<AppState>,
    upstream: &UpstreamConfig,
    value: &Value,
) -> Response {
    let probe = value.get("probe").and_then(Value::as_bool).unwrap_or(false);
    let confirm_cost = value.get("confirmCost").and_then(Value::as_bool).unwrap_or(false);
    let started = Instant::now();
    let base = upstream.base_url.as_deref().unwrap_or("").trim_end_matches('/');
    let secret = value
        .get("apiKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(ToString::to_string)
        .or_else(|| resolve_auth_secret(&upstream.auth).ok().flatten());
    let inline_key = value.get("apiKey").is_some();
    let secret = if secret.is_none() && crate::config::auth_has_secret(&upstream.auth) && !inline_key {
        return error_response(
            StatusCode::UNPROCESSABLE_ENTITY,
            "CREDENTIAL_UNAVAILABLE",
            json!({"code": "CREDENTIAL_UNAVAILABLE", "message": "configured credential is unavailable"}),
            "",
        );
    } else {
        secret.filter(|value| !value.is_empty())
    };
    let runtime = state.runtime();
    let client = runtime.transport.client();
    let timeout = Duration::from_millis(upstream.timeout_ms.min(30_000));
    let (url, mut headers) = match upstream.protocol {
        Protocol::Openai => {
            let mut headers = HeaderMap::new();
            if let Some(secret) = &secret {
                if let Ok(value) = HeaderValue::from_str(&format!("Bearer {secret}")) {
                    headers.insert(header::AUTHORIZATION, value);
                }
            }
            (format!("{base}/models"), headers)
        }
        Protocol::Anthropic => {
            let mut headers = HeaderMap::new();
            if let Some(secret) = &secret {
                if let Ok(value) = HeaderValue::from_str(secret) {
                    headers.insert("x-api-key", value);
                }
            }
            headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
            (format!("{base}/v1/models"), headers)
        }
        Protocol::Gemini => {
            let url = match &secret {
                Some(secret) => format!("{base}/v1beta/models?key={}", url::form_urlencoded::byte_serialize(secret.as_bytes()).collect::<String>()),
                None => format!("{base}/v1beta/models"),
            };
            (url, HeaderMap::new())
        }
    };
    let response = match client.get(&url).headers(headers.clone()).timeout(timeout).send().await {
        Ok(response) => response,
        Err(error) => {
            let code = if error.is_timeout() { "TIMEOUT" } else { "NETWORK_ERROR" };
            let message = redact(secret.as_deref(), &error.to_string());
            return axum::Json(json!({
                "status": "error",
                "code": code,
                "message": message,
                "models": [],
                "latency_ms": started.elapsed().as_millis() as u64,
                "cost_warning": false,
            }))
            .into_response();
        }
    };
    let status = response.status().as_u16();
    let body = response.text().await.unwrap_or_default();
    let mut models = extract_models(upstream.protocol, &body);
    if probe && status == 200 {
        if !confirm_cost {
            return (
                StatusCode::CONFLICT,
                axum::Json(json!({
                    "status": "confirmation_required",
                    "code": "COST_CONFIRMATION_REQUIRED",
                    "message": "A probe request may incur model usage costs. Confirm before proceeding.",
                    "cost_warning": true,
                    "models": models,
                })),
            )
                .into_response();
        }
        let model = value
            .get("model")
            .and_then(Value::as_str)
            .or_else(|| upstream.default_model())
            .or_else(|| models.first().map(String::as_str))
            .unwrap_or("");
        if model.is_empty() {
            return axum::Json(json!({
                "status": "error",
                "code": "NO_MODELS",
                "message": "No model available for probe.",
                "models": models,
                "latency_ms": started.elapsed().as_millis() as u64,
                "cost_warning": true,
            }))
            .into_response();
        }
        let (probe_url, probe_body) = match upstream.protocol {
            Protocol::Openai => (
                format!("{base}/chat/completions"),
                json!({"model": model, "messages": [{"role": "user", "content": "ping"}], "max_tokens": 1}),
            ),
            Protocol::Anthropic => (
                format!("{base}/v1/messages"),
                json!({"model": model, "max_tokens": 1, "messages": [{"role": "user", "content": "ping"}]}),
            ),
            Protocol::Gemini => (
                format!("{base}/v1beta/models/{model}:generateContent?key={}", url::form_urlencoded::byte_serialize(secret.as_deref().unwrap_or("").as_bytes()).collect::<String>()),
                json!({"contents": [{"parts": [{"text": "ping"}]}]}),
            ),
        };
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let probe_response = client
            .post(&probe_url)
            .headers(headers)
            .timeout(timeout)
            .json(&probe_body)
            .send()
            .await;
        match probe_response {
            Ok(response) => {
                let probe_status = response.status().as_u16();
                let probe_text = response.text().await.unwrap_or_default();
                if probe_status == 200 {
                    return axum::Json(json!({
                        "status": "ok",
                        "code": "OK",
                        "message": "Discovery and model probe succeeded.",
                        "models": models,
                        "probe": true,
                        "latency_ms": started.elapsed().as_millis() as u64,
                        "cost_warning": true,
                    }))
                    .into_response();
                }
                let (code, message) = classify_status(probe_status, &models);
                return axum::Json(json!({
                    "status": "error",
                    "code": code,
                    "message": redact(secret.as_deref(), &format!("{message} ({probe_status}) {probe_text}")),
                    "models": models,
                    "probe": true,
                    "latency_ms": started.elapsed().as_millis() as u64,
                    "cost_warning": true,
                }))
                .into_response();
            }
            Err(error) => {
                let code = if error.is_timeout() { "TIMEOUT" } else { "NETWORK_ERROR" };
                return axum::Json(json!({
                    "status": "error",
                    "code": code,
                    "message": redact(secret.as_deref(), &error.to_string()),
                    "models": models,
                    "probe": true,
                    "latency_ms": started.elapsed().as_millis() as u64,
                    "cost_warning": true,
                }))
                .into_response();
            }
        }
    }
    let (code, message) = classify_status(status, &models);
    if code == "OK" {
        models.retain(|model| model != "*");
    }
    axum::Json(json!({
        "status": if code == "OK" { "ok" } else { "error" },
        "code": code,
        "message": redact(secret.as_deref(), &format!("{message} (HTTP {status})")),
        "models": models,
        "latency_ms": started.elapsed().as_millis() as u64,
        "cost_warning": false,
    }))
    .into_response()
}

fn extract_models(protocol: Protocol, body: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let items = match protocol {
        Protocol::Openai | Protocol::Anthropic => value.get("data").and_then(Value::as_array),
        Protocol::Gemini => value.get("models").and_then(Value::as_array),
    };
    items
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let raw = entry
                        .get("id")
                        .or_else(|| entry.get("name"))
                        .and_then(Value::as_str)?;
                    Some(raw.trim().trim_start_matches("models/").to_string())
                })
                .filter(|entry| !entry.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

trait DefaultModel {
    fn default_model(&self) -> Option<&str>;
}

impl DefaultModel for UpstreamConfig {
    fn default_model(&self) -> Option<&str> {
        self.models
            .iter()
            .find(|model| model.as_str() != "*")
            .map(String::as_str)
    }
}
