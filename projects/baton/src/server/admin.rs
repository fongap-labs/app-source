use crate::app::{AppState, RequestId, is_loopback_host};
use crate::config::{APP_VERSION, Config};
use crate::core::routing::RuntimeRouter;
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
use std::sync::Arc;
use std::time::Instant;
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

#[cfg(feature = "desktop-ui")]
pub async fn login(Extension(request_id): Extension<RequestId>) -> Response {
    simple_error(StatusCode::FORBIDDEN, "CLIENT_ONLY", &request_id.0)
}

#[cfg(not(feature = "desktop-ui"))]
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
    let secure = if state.config.server.secure_cookies {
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
    let secure = if state.config.server.secure_cookies {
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
    let upstreams = state.router.upstream_health_snapshot(&state.config, now);
    let models = model_catalog(&state.config);
    let aliases = state.config.effective_aliases();
    let ledger_totals = state
        .ledger
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .summary(0);
    let entitlements = match &state.config.entitlements {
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
            "capabilities": RuntimeRouter::resolve_entitlements(&state.config),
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
        "configured": state.configured,
        "uptime_ms": state.started.elapsed().as_millis() as u64,
        "listen": {
            "host": state.listen_host,
            "port": state.listen_port,
            "loopback": is_loopback_host(&state.listen_host),
        },
        "gatewayUrl": state.gateway_url,
        "privacy": {
            "enabled": state.config.privacy.enabled,
            "rulesVersion": state.privacy.version(),
            "rulesCount": state.privacy.rule_count(),
            "warning": state.privacy_warning,
        },
        "upstreams": upstreams,
        "models": models,
        "aliases": aliases,
        "routing": state.config.routing,
        "limits": state.config.limits,
        "network": {
            "proxyConfigured": state.config.network.proxy.is_some(),
            "customCaConfigured": state.config.network.custom_ca_file.is_some(),
            "connectTimeoutMs": state.config.network.connect_timeout_ms,
            "poolIdlePerHost": state.config.network.pool_idle_per_host,
        },
        "storage": {
            "persistUsage": state.config.storage.persist_usage,
            "dataDirConfigured": true,
        },
        "entitlements": entitlements,
        "usage": {
            "totals": ledger_totals.totals,
            "providers": ledger_totals.providers,
        },
        "server": {
            "secureCookies": state.config.server.secure_cookies,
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
    let default_limit = state.config.limits.max_logs.min(100);
    let limit = query
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(default_limit)
        .clamp(1, state.config.limits.max_logs);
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
        "models": model_catalog(&state.config),
        "aliases": state.config.effective_aliases(),
    }))
    .into_response()
}

pub async fn providers_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let upstreams = state
        .router
        .upstream_health_snapshot(&state.config, Instant::now());
    axum::Json(json!({"providers": upstreams})).into_response()
}

pub async fn route_preview(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !state.configured {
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
    if model.is_empty() || model.chars().count() > state.config.limits.max_model_chars {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_MODEL", &request_id.0);
    }
    let decision = state.router.route_preview(&state.config, model);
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
    if text.is_empty() || text.chars().count() > state.config.limits.max_mask_preview_chars {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_TEXT", &request_id.0);
    }
    let mut masker = state.privacy.masker();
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
    let value = serde_json::to_value(&state.config).unwrap_or_else(|_| json!({}));
    axum::Json(json!({"config": value, "pathConfigured": state.config_path.is_some()}))
        .into_response()
}

pub async fn config_put(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some(path) = state.config_path.clone() else {
        return simple_error(StatusCode::CONFLICT, "CONFIG_PATH_REQUIRED", &request_id.0);
    };
    let value =
        match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    let config = match Config::from_value(value) {
        Ok(config) => config,
        Err(_) => {
            return simple_error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "INVALID_CONFIG",
                &request_id.0,
            );
        }
    };
    let raw = match serde_json::to_vec_pretty(&config) {
        Ok(raw) => raw,
        Err(_) => {
            return simple_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                &request_id.0,
            );
        }
    };
    if let Err(error) = save_config_atomic(&path, &raw) {
        warn!(%error, "failed to save configuration");
        return simple_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CONFIG_SAVE_FAILED",
            &request_id.0,
        );
    }
    axum::Json(json!({"saved": true, "applied": false, "restartRequired": true})).into_response()
}

fn model_catalog(config: &Config) -> Vec<Value> {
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

async fn parse_admin_json(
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
