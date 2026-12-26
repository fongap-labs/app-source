use crate::app::{AppState, RequestId, RuntimeState, is_loopback_host};
use crate::config::{APP_VERSION, Config, ConfigError, preflight_keyring_credentials};
use crate::core::routing::RuntimeRouter;
use crate::forward::UpstreamTransport;
use crate::privacy::PrivacyEngine;
use crate::server::body::{BodyError, is_json_content_type, read_limited};
use crate::server::errors::simple_error;
use crate::storage::save_config_atomic;
use axum::Extension;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tracing::warn;

pub async fn session_status(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
    headers: HeaderMap,
) -> Response {
    axum::Json(
        json!({"authenticated": crate::server::auth::is_admin_authenticated(&state, &headers)}),
    )
    .into_response()
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let now = Instant::now();
    {
        let mut guard = state
            .login_guard
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if guard.is_blocked(now) {
            return simple_error(StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", &request_id.0);
        }
    }
    let value =
        match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    let Some(token) = value
        .get("token")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
    else {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_REQUEST", &request_id.0);
    };
    if token.is_empty() || token.len() > 512 {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_REQUEST", &request_id.0);
    }
    if !state.validate_admin_token(token) {
        let mut guard = state
            .login_guard
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        guard.record_failure(now);
        return simple_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", &request_id.0);
    }
    state
        .login_guard
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .record_success();
    let session = state.issue_session();
    let secure = if state.runtime().config.server.secure_cookies {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "baton_session={session}; HttpOnly; SameSite=Strict; Path=/; Max-Age=43200{secure}"
    );
    let mut response = (StatusCode::OK, axum::Json(json!({"authenticated": true}))).into_response();
    if let Ok(value) = header::HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

pub async fn logout(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
) -> Response {
    let _ = request_id;
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| crate::server::auth::cookie_token(value, "baton_session"));
    if let Some(token) = cookie {
        state.revoke_session(&token);
    }
    let secure = if state.runtime().config.server.secure_cookies {
        "; Secure"
    } else {
        ""
    };
    let clear = format!("baton_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{secure}");
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = header::HeaderValue::from_str(&clear) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

pub async fn state_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let now = Instant::now();
    let upstreams = state.router.upstream_health_snapshot(&state.runtime().config, now);
    let models = model_catalog(&state.runtime().config);
    let aliases = state.runtime().config.effective_aliases();
    let ledger_totals = state
        .ledger
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .summary(0);
    let entitlements = match &state.runtime().config.entitlements {
        Some(entitlements) => json!({
            "configured": true,
            "member": {
                "status": entitlements.member.status,
                "planId": entitlements.member.plan_id,
            },
            "plans": entitlements.plans.iter().map(|(id, plan)| json!({
                "id": id,
                "capabilities": plan.capabilities,
            })).collect::<Vec<_>>(),
            "capabilities": RuntimeRouter::resolve_entitlements(&state.runtime().config),
        }),
        None => json!({
            "configured": false,
            "member": null,
            "plans": [],
            "capabilities": crate::config::CORE_CAPABILITIES,
        }),
    };
    let payload = json!({
        "version": APP_VERSION,
        "configured": state.is_configured(),
        "uptime_ms": state.started.elapsed().as_millis() as u64,
        "listen": {
            "host": state.listen_host,
            "port": state.listen_port,
            "loopback": is_loopback_host(&state.listen_host),
        },
        "gatewayUrl": state.gateway_url,
        "privacy": {
            "enabled": state.runtime().config.privacy.enabled,
            "mode": state.runtime().config.privacy.mode,
            "rulesVersion": state.runtime().privacy.version(),
            "rulesCount": state.runtime().privacy.rule_count(),
            "customRulesCount": state.runtime().config.privacy.custom_rules.len(),
            "maskToolArguments": state.runtime().config.privacy.mask_tool_arguments,
            "warning": state.runtime().privacy_warning
                .clone()
                .or_else(|| {
                    if state.runtime().config.privacy.enabled
                        && !state.runtime().config.privacy.mask_tool_arguments
                    {
                        Some("工具参数未脱敏以保证执行安全".to_string())
                    } else {
                        None
                    }
                }),
        },
        "upstreams": upstreams,
        "models": models,
        "aliases": aliases,
        "routing": state.runtime().config.routing,
        "limits": state.runtime().config.limits,
        "network": {
            "proxyConfigured": state.runtime().config.network.proxy.is_some(),
            "customCaConfigured": state.runtime().config.network.custom_ca_file.is_some(),
            "connectTimeoutMs": state.runtime().config.network.connect_timeout_ms,
            "poolIdlePerHost": state.runtime().config.network.pool_idle_per_host,
        },
        "storage": {
            "persistUsage": state.runtime().config.storage.persist_usage,
            "dataDirConfigured": true,
        },
        "entitlements": entitlements,
        "usage": {
            "totals": ledger_totals.totals,
            "providers": ledger_totals.providers,
        },
        "server": {
            "secureCookies": state.runtime().config.server.secure_cookies,
        },
    });
    axum::Json(payload).into_response()
}

pub async fn usage_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let summary = state
        .ledger
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .summary(0);
    axum::Json(json!({"totals": summary.totals, "providers": summary.providers})).into_response()
}

pub async fn logs_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let default_limit = state.runtime().config.limits.max_logs.min(100);
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(default_limit)
        .clamp(1, state.runtime().config.limits.max_logs);
    let summary = state
        .ledger
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .summary(limit);
    axum::Json(json!({"logs": summary.recent_logs})).into_response()
}

pub async fn models_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    axum::Json(json!({
        "models": model_catalog(&state.runtime().config),
        "aliases": state.runtime().config.effective_aliases(),
    }))
    .into_response()
}

pub async fn route_preview(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !state.is_configured() {
        return simple_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "GATEWAY_NOT_CONFIGURED",
            &request_id.0,
        );
    }
    let value =
        match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    let Some(model) = value
        .get("model")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
    else {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_MODEL", &request_id.0);
    };
    if model.is_empty() || model.chars().count() > state.runtime().config.limits.max_model_chars {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_MODEL", &request_id.0);
    }
    let decision = state.router.route_preview(
        &state.runtime().config,
        model,
        value.get("sessionId").and_then(Value::as_str),
    );
    axum::Json(decision).into_response()
}

pub async fn mask_preview(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value =
        match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    let Some(text) = value.get("text").and_then(|entry| entry.as_str()) else {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_TEXT", &request_id.0);
    };
    if text.is_empty() || text.chars().count() > state.runtime().config.limits.max_mask_preview_chars {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_TEXT", &request_id.0);
    }
    let mut masker = state.runtime().privacy.masker();
    match masker.mask_text(text) {
        Ok(masked) => {
            axum::Json(json!({"masked": masked, "stats": masker.stats()})).into_response()
        }
        Err(_) => simple_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "MASKING_FAILED",
            &request_id.0,
        ),
    }
}

pub async fn agent_config(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value =
        match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    let Some(protocol) = value.get("protocol").and_then(|entry| entry.as_str()) else {
        return simple_error(
            StatusCode::BAD_REQUEST,
            "UNSUPPORTED_PROTOCOL",
            &request_id.0,
        );
    };
    let base = match normalize_loopback_gateway_url(&state.gateway_url) {
        Ok(base) => base,
        Err(code) => return simple_error(StatusCode::UNPROCESSABLE_ENTITY, code, &request_id.0),
    };
    let env = match protocol {
        "openai" => json!({
            "OPENAI_BASE_URL": format!("{base}/v1"),
            "OPENAI_API_KEY": "baton-local",
        }),
        "anthropic" => json!({
            "ANTHROPIC_BASE_URL": base,
            "ANTHROPIC_API_KEY": "baton-local",
        }),
        "gemini" => json!({
            "GOOGLE_GEMINI_BASE_URL": base,
            "GEMINI_API_KEY": "baton-local",
        }),
        _ => {
            return simple_error(
                StatusCode::BAD_REQUEST,
                "UNSUPPORTED_PROTOCOL",
                &request_id.0,
            );
        }
    };
    axum::Json(json!({"protocol": protocol, "gatewayUrl": base, "env": env})).into_response()
}

pub async fn config_get(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let running = serde_json::to_value(&state.runtime().config).unwrap_or_else(|_| json!({}));
    let saved = match &state.config_path {
        Some(path) if path.exists() => match Config::load_from_path(path) {
            Ok(config) => serde_json::to_value(&config).unwrap_or_else(|_| running.clone()),
            Err(_) => running.clone(),
        },
        _ => running.clone(),
    };
    axum::Json(json!({
        "config": saved,
        "runningConfig": running,
        "pathConfigured": state.config_path.is_some(),
        "revision": state.config_revision(),
    }))
    .into_response()
}

pub async fn config_validate(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value =
        match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    match validate_config_value(value) {
        Ok(_) => axum::Json(json!({"valid": true})).into_response(),
        Err(error) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            axum::Json(json!({"valid": false, "error": error})),
        )
            .into_response(),
    }
}

pub async fn config_put(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value =
        match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    let base_revision = parse_base_revision(&headers, &value);
    let mut config_value = value;
    if let Some(object) = config_value.as_object_mut() {
        object.remove("baseRevision");
    }
    let config = match validate_config_value(config_value) {
        Ok(config) => config,
        Err(error) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                axum::Json(json!({
                    "code": "INVALID_CONFIG",
                    "error": error,
                    "request_id": request_id.0,
                })),
            )
                .into_response();
        }
    };
    match commit_config(&state, config, base_revision, &request_id.0) {
        Ok(payload) => axum::Json(payload).into_response(),
        Err((status, payload)) => (status, axum::Json(payload)).into_response(),
    }
}

pub async fn config_restore(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    let Some(path) = state.config_path.clone() else {
        return simple_error(StatusCode::CONFLICT, "CONFIG_PATH_REQUIRED", &request_id.0);
    };
    let backup = path.with_extension("json.bak");
    let mut revision = state
        .config_guard
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let raw = match std::fs::read(&backup) {
        Ok(raw) => raw,
        Err(_) => {
            return simple_error(
                StatusCode::NOT_FOUND,
                "CONFIG_BACKUP_MISSING",
                &request_id.0,
            );
        }
    };
    let value: Value = match serde_json::from_slice(&raw) {
        Ok(value) => value,
        Err(_) => {
            return simple_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_CONFIG",
                &request_id.0,
            );
        }
    };
    let config = match validate_config_value(value) {
        Ok(config) => config,
        Err(error) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                axum::Json(json!({
                    "code": "INVALID_CONFIG",
                    "error": error,
                    "request_id": request_id.0,
                })),
            )
                .into_response();
        }
    };
    let apply = match prepare_config_apply(&state, &config) {
        Ok(apply) => apply,
        Err(error) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                axum::Json(json!({
                    "code": "INVALID_CONFIG",
                    "error": error,
                    "request_id": request_id.0,
                })),
            )
                .into_response();
        }
    };
    let restored = match serde_json::to_vec_pretty(&config) {
        Ok(raw) => raw,
        Err(_) => {
            return simple_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                &request_id.0,
            );
        }
    };
    if let Err(error) = save_config_atomic(&path, &restored) {
        warn!(%error, "failed to restore configuration");
        return simple_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CONFIG_SAVE_FAILED",
            &request_id.0,
        );
    }
    let restart_reason = apply.restart_reason();
    let restart_required = restart_reason.is_some();
    if !restart_required {
        commit_config_apply(&state, apply);
    }
    *revision += 1;
    axum::Json(json!({
        "saved": true,
        "restored": true,
        "applied": !restart_required,
        "restartRequired": restart_required,
        "restartReason": restart_reason,
        "revision": *revision,
    }))
    .into_response()
}

pub async fn restart(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    let container = std::env::var("BATON_DELIVERY").ok().as_deref() == Some("docker")
        || std::path::Path::new("/.dockerenv").exists();
    if container {
        return (
            StatusCode::CONFLICT,
            axum::Json(json!({
                "code": "CONTAINER_RESTART_REQUIRED",
                "message": "Restart the Docker container to apply this configuration.",
                "request_id": request_id.0,
            })),
        )
            .into_response();
    }
    let executable = match std::env::current_exe() {
        Ok(path) => path,
        Err(_) => {
            return simple_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RESTART_FAILED",
                &request_id.0,
            );
        }
    };
    let mut command = Command::new(executable);
    command.env("BATON_RESTART", "1");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(config_path) = &state.config_path {
        if !args.iter().any(|arg| arg == "--config") {
            command.arg("--config").arg(config_path);
        }
    }
    command.args(args);
    if command.spawn().is_err() {
        return simple_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "RESTART_FAILED",
            &request_id.0,
        );
    }
    std::thread::sleep(Duration::from_millis(200));
    std::process::exit(0);
}

fn validate_config_value(value: Value) -> Result<Config, Value> {
    let config = Config::from_value(value.clone()).map_err(|error| config_error_json(&error))?;
    preflight_keyring_credentials(&config).map_err(|error| {
        json!({
            "code": "CONFIG_CREDENTIAL_UNAVAILABLE",
            "path": "config",
            "message": error.to_string(),
        })
    })?;
    Ok(config)
}

fn config_error_json(error: &crate::config::ConfigError) -> Value {
    json!({
        "code": error.code,
        "path": error.path,
        "message": error.message,
    })
}

fn parse_base_revision(headers: &HeaderMap, value: &Value) -> Option<u64> {
    if let Some(header) = headers.get("if-match").and_then(|entry| entry.to_str().ok()) {
        if let Some(revision) = header.trim().trim_matches('"').parse::<u64>().ok() {
            return Some(revision);
        }
    }
    value.get("baseRevision").and_then(Value::as_u64)
}

pub async fn config_status(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let runtime = state.runtime();
    let saved = state.config_path.as_ref().and_then(|path| {
        if path.exists() {
            Config::load_from_path(path).ok()
        } else {
            None
        }
    });
    let applied = saved.as_ref() == Some(&runtime.config);
    let restart_fields = saved
        .as_ref()
        .map(|config| restart_required_fields(&runtime.config, config))
        .unwrap_or_default();
    axum::Json(json!({
        "saved": saved.is_some(),
        "applied": applied,
        "restartRequired": !restart_fields.is_empty(),
        "restartFields": restart_fields,
        "revision": state.config_revision(),
        "configPath": state.config_path.as_ref().map(|path| path.display().to_string()),
    }))
    .into_response()
}

struct ConfigApply {
    runtime: RuntimeState,
    restart_fields: Vec<&'static str>,
}

impl ConfigApply {
    fn restart_required(&self) -> bool {
        !self.restart_fields.is_empty()
    }

    fn restart_reason(&self) -> Option<&'static str> {
        if self.restart_required() {
            Some("LISTEN_OR_CREDENTIAL_CHANGE")
        } else {
            None
        }
    }
}

fn restart_required_fields(old: &Config, new: &Config) -> Vec<&'static str> {
    let mut fields = Vec::new();
    if old.server.host != new.server.host {
        fields.push("server.host");
    }
    if old.server.port != new.server.port {
        fields.push("server.port");
    }
    if old.server.admin_token_env != new.server.admin_token_env
        || old.server.admin_token_file != new.server.admin_token_file
        || old.server.admin_token_keyring_service != new.server.admin_token_keyring_service
        || old.server.admin_token_keyring_account != new.server.admin_token_keyring_account
    {
        fields.push("server.admin_token");
    }
    if old.server.gateway_key_env != new.server.gateway_key_env
        || old.server.gateway_key_file != new.server.gateway_key_file
        || old.server.gateway_key_keyring_service != new.server.gateway_key_keyring_service
        || old.server.gateway_key_keyring_account != new.server.gateway_key_keyring_account
    {
        fields.push("server.gateway_key");
    }
    if old.limits.max_request_bytes != new.limits.max_request_bytes {
        fields.push("limits.max_request_bytes");
    }
    if old.storage.data_dir != new.storage.data_dir {
        fields.push("storage.data_dir");
    }
    fields
}

fn prepare_config_apply(state: &AppState, config: &Config) -> Result<ConfigApply, Value> {
    let current = state.runtime();
    let restart_fields = restart_required_fields(&current.config, config);
    let transport = UpstreamTransport::build(config)
        .map_err(|error| config_error_json(&ConfigError::new("CONFIG_TRANSPORT_INVALID", "network", error)))?;
    let (privacy, privacy_warning) =
        PrivacyEngine::load(&config.privacy, config.limits.max_mask_entries);
    Ok(ConfigApply {
        runtime: RuntimeState {
            config: config.clone(),
            privacy,
            privacy_warning,
            transport: Arc::new(transport),
            concurrency: Arc::new(Semaphore::new(config.limits.max_concurrent_requests)),
        },
        restart_fields,
    })
}

fn commit_config_apply(state: &AppState, apply: ConfigApply) {
    let has_sources = apply.runtime.config.upstreams.iter().any(|upstream| upstream.enabled)
        || !apply.runtime.config.subscriptions.is_empty();
    state.configured.store(has_sources, Ordering::Release);
    state.commit_runtime(apply.runtime);
}

pub(crate) fn commit_config(
    state: &Arc<AppState>,
    mut config: Config,
    base_revision: Option<u64>,
    request_id: &str,
) -> Result<Value, (StatusCode, Value)> {
    let Some(path) = state.config_path.clone() else {
        return Err((
            StatusCode::CONFLICT,
            json!({"code": "CONFIG_PATH_REQUIRED", "request_id": request_id}),
        ));
    };
    let mut revision = state
        .config_guard
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(expected) = base_revision {
        if expected != *revision {
            return Err((
                StatusCode::CONFLICT,
                json!({
                    "code": "CONFIG_CONFLICT",
                    "currentRevision": *revision,
                    "request_id": request_id,
                }),
            ));
        }
    }
    config = validate_config_value(serde_json::to_value(&config).map_err(|_| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"code": "INVALID_CONFIG", "request_id": request_id}),
        )
    })?)
    .map_err(|error| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"code": "INVALID_CONFIG", "error": error, "request_id": request_id}),
        )
    })?;
    let apply = prepare_config_apply(state, &config).map_err(|error| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"code": "INVALID_CONFIG", "error": error, "request_id": request_id}),
        )
    })?;
    let raw = serde_json::to_vec_pretty(&config).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"code": "INTERNAL_ERROR", "request_id": request_id}),
        )
    })?;
    if let Err(error) = save_config_atomic(&path, &raw) {
        warn!(%error, "failed to save configuration");
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"code": "CONFIG_SAVE_FAILED", "request_id": request_id}),
        ));
    }
    let restart_reason = apply.restart_reason();
    let restart_required = restart_reason.is_some();
    if !restart_required {
        commit_config_apply(state, apply);
    }
    *revision += 1;
    Ok(json!({
        "saved": true,
        "applied": !restart_required,
        "restartRequired": restart_required,
        "restartReason": restart_reason,
        "revision": *revision,
    }))
}

pub(crate) fn model_catalog(config: &Config) -> Vec<Value> {
    let mut models: BTreeMap<String, Value> = BTreeMap::new();
    for upstream in &config.upstreams {
        for model in &upstream.models {
            if model == "*" {
                continue;
            }
            let entry = models.entry(model.clone()).or_insert_with(|| {
                json!({
                    "id": model,
                    "displayName": model,
                    "aliases": [],
                    "capabilities": [],
                    "upstreams": [],
                })
            });
            if let Some(upstreams) = entry
                .get_mut("upstreams")
                .and_then(|value| value.as_array_mut())
            {
                if !upstreams
                    .iter()
                    .any(|value| value.as_str() == Some(upstream.id.as_str()))
                {
                    upstreams.push(Value::String(upstream.id.clone()));
                }
            }
        }
        for (source, target) in &upstream.model_map {
            models.entry(source.clone()).or_insert_with(|| {
                json!({
                    "id": source,
                    "displayName": source,
                    "aliases": [],
                    "capabilities": [],
                    "upstreams": [upstream.id],
                })
            });
            models.entry(target.clone()).or_insert_with(|| {
                json!({
                    "id": target,
                    "displayName": target,
                    "aliases": [],
                    "capabilities": [],
                    "upstreams": [upstream.id],
                })
            });
        }
    }
    for configured in &config.models {
        let mut entry = json!({
            "id": configured.id,
            "displayName": configured.display_name.clone().unwrap_or_else(|| configured.id.clone()),
            "aliases": configured.aliases,
            "capabilities": configured.capabilities,
            "upstreams": [],
        });
        if let Some(existing) = models.get(&configured.id) {
            if let Some(upstreams) = existing.get("upstreams") {
                entry["upstreams"] = upstreams.clone();
            }
        }
        models.insert(configured.id.clone(), entry);
    }
    for (alias, target) in config.effective_aliases() {
        let entry = models.entry(alias.clone()).or_insert_with(|| {
            json!({
                "id": alias,
                "displayName": alias,
                "aliases": [],
                "capabilities": [],
                "upstreams": [],
                "target": target,
            })
        });
        if let Some(object) = entry.as_object_mut() {
            object.insert("target".to_string(), Value::String(target));
        }
    }
    models.into_values().collect()
}

pub(crate) async fn parse_admin_json(
    headers: &HeaderMap,
    body: Body,
    max_bytes: usize,
    request_id: &str,
) -> Result<Value, Response> {
    if !is_json_content_type(headers) {
        return Err(simple_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "UNSUPPORTED_MEDIA_TYPE",
            request_id,
        ));
    }
    let raw = match read_limited(body, max_bytes).await {
        Ok(bytes) => bytes,
        Err(BodyError::TooLarge) => {
            return Err(simple_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "PAYLOAD_TOO_LARGE",
                request_id,
            ));
        }
        Err(BodyError::ReadFailed) => {
            return Err(simple_error(
                StatusCode::BAD_REQUEST,
                "INVALID_REQUEST",
                request_id,
            ));
        }
    };
    if raw.is_empty() {
        return Err(simple_error(
            StatusCode::BAD_REQUEST,
            "INVALID_JSON",
            request_id,
        ));
    }
    serde_json::from_slice(&raw)
        .map_err(|_| simple_error(StatusCode::BAD_REQUEST, "INVALID_JSON", request_id))
}

fn normalize_loopback_gateway_url(value: &str) -> Result<String, &'static str> {
    let parsed = url::Url::parse(value).map_err(|_| "INVALID_GATEWAY_URL")?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("INVALID_GATEWAY_URL");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("INVALID_GATEWAY_URL");
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("INVALID_GATEWAY_URL");
    }
    if parsed.path() != "/" && parsed.path() != "" {
        return Err("INVALID_GATEWAY_URL");
    }
    let Some(host) = parsed.host_str() else {
        return Err("INVALID_GATEWAY_URL");
    };
    if !matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]") {
        return Err("GATEWAY_URL_NOT_LOOPBACK");
    }
    let port = parsed.port().or_else(|| match parsed.scheme() {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    });
    let normalized_host = if host == "::1" || host == "[::1]" {
        "[::1]".to_string()
    } else {
        host.to_string()
    };
    match port {
        Some(port) => Ok(format!(
            "{}://{}:{}",
            parsed.scheme(),
            normalized_host,
            port
        )),
        None => Ok(format!("{}://{}", parsed.scheme(), normalized_host)),
    }
}
