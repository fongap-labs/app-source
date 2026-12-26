use crate::app::{AppState, RequestId};
use crate::server::admin::parse_admin_json;
use crate::server::errors::simple_error;
use crate::storage::atomic_write;
use axum::body::Body;
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const CLIENTS: &[(&str, &str, &str)] = &[
    ("delta", "Delta", ".delta/config.json"),
    ("dsh", "DSH", ".dsh/config.json"),
    ("opencode", "OpenCode", ".config/opencode/opencode.json"),
    ("codex", "Codex", ".codex/config.toml"),
    ("claude-code", "Claude Code", ".claude/settings.json"),
    ("gemini-cli", "Gemini CLI", ".gemini/settings.json"),
];

fn client_spec(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    CLIENTS.iter().copied().find(|(key, _, _)| *key == id)
}

fn docker_delivery() -> bool {
    std::env::var("BATON_DELIVERY").ok().as_deref() == Some("docker")
        || std::path::Path::new("/.dockerenv").exists()
}

fn wiring_home() -> PathBuf {
    if let Ok(path) = std::env::var("BATON_WIRING_HOME") {
        if !path.trim().is_empty() {
            return PathBuf::from(path.trim());
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
    {
        return PathBuf::from(home);
    }
    PathBuf::from(".")
}

fn gateway_url(state: &AppState) -> Result<String, &'static str> {
    if let Ok(value) = std::env::var("BATON_EXTERNAL_URL") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.trim_end_matches('/').to_string());
        }
    }
    let configured = std::env::var("BATON_GATEWAY_URL")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty());
    if docker_delivery() {
        return configured.ok_or("EXTERNAL_GATEWAY_URL_REQUIRED");
    }
    Ok(configured.unwrap_or_else(|| state.gateway_url.trim_end_matches('/').to_string()))
}

fn gateway_key(state: &AppState) -> Option<&str> {
    state.gateway_keys.first().map(String::as_str)
}

fn default_model(state: &AppState) -> Option<String> {
    let config = &state.runtime().config;
    if let Some(default) = &config.default_model {
        return Some(default.clone());
    }
    config
        .all_models()
        .into_iter()
        .find(|model| model != "*" && !config.is_model_disabled(model))
}

fn error_response(status: StatusCode, code: &str, request_id: &str) -> Response {
    simple_error(status, code, request_id)
}

pub async fn detect_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let home = wiring_home();
    let clients = CLIENTS
        .iter()
        .map(|(id, name, relative)| {
            let path = home.join(relative);
            json!({
                "id": id,
                "name": name,
                "configPath": path.display().to_string(),
                "detected": path.exists(),
            })
        })
        .collect::<Vec<_>>();
    axum::Json(json!({
        "delivery": if docker_delivery() { "docker" } else { "desktop" },
        "detectionAvailable": !docker_delivery(),
        "home": home.display().to_string(),
        "clients": clients,
        "gatewayUrl": gateway_url(&state).ok(),
        "gatewayKeyConfigured": gateway_key(&state).is_some(),
        "defaultModel": default_model(&state),
    }))
    .into_response()
}

pub async fn config_handler(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let client = value
        .get("client")
        .and_then(Value::as_str)
        .unwrap_or("delta");
    let Some((_, name, relative)) = client_spec(client) else {
        return error_response(StatusCode::BAD_REQUEST, "UNSUPPORTED_CLIENT", &request_id.0);
    };
    let url = match gateway_url(&state) {
        Ok(url) => url,
        Err(code) => return error_response(StatusCode::UNPROCESSABLE_ENTITY, code, &request_id.0),
    };
    let Some(key) = gateway_key(&state) else {
        return error_response(StatusCode::CONFLICT, "GATEWAY_KEY_MISSING", &request_id.0);
    };
    let Some(model) = default_model(&state) else {
        return error_response(StatusCode::CONFLICT, "NO_MODEL_AVAILABLE", &request_id.0);
    };
    let (env, config_files) = generate_config(client, &url, key, &model, &wiring_home().join(relative));
    axum::Json(json!({
        "client": client,
        "name": name,
        "gatewayUrl": url,
        "model": model,
        "env": env,
        "configFiles": config_files,
        "delivery": if docker_delivery() { "docker" } else { "desktop" },
    }))
    .into_response()
}

fn generate_config(
    client: &str,
    url: &str,
    key: &str,
    model: &str,
    config_path: &Path,
) -> (Value, Vec<Value>) {
    match client {
        "claude-code" => {
            let env = json!({
                "ANTHROPIC_BASE_URL": url,
                "ANTHROPIC_API_KEY": key,
                "ANTHROPIC_MODEL": model,
            });
            let snippet = json!({"env": env});
            (env, vec![json!({"path": config_path.display().to_string(), "format": "json", "content": snippet})])
        }
        "gemini-cli" => {
            let env = json!({
                "GOOGLE_GEMINI_BASE_URL": url,
                "GEMINI_API_KEY": key,
                "GEMINI_MODEL": model,
            });
            let snippet = json!({"env": env, "model": {"name": model}});
            (env, vec![json!({"path": config_path.display().to_string(), "format": "json", "content": snippet})])
        }
        "codex" => {
            let env = json!({
                "OPENAI_BASE_URL": format!("{url}/v1"),
                "OPENAI_API_KEY": key,
                "OPENAI_MODEL": model,
            });
            let content = format!(
                "[model_providers.baton]\nname = \"Baton\"\nbase_url = \"{url}/v1\"\nwire_api = \"responses\"\n\nmodel = \"{model}\"\nmodel_provider = \"baton\"\n"
            );
            (env, vec![json!({"path": config_path.display().to_string(), "format": "toml", "content": content})])
        }
        _ => {
            let env = json!({
                "OPENAI_BASE_URL": format!("{url}/v1"),
                "OPENAI_API_KEY": key,
                "OPENAI_MODEL": model,
            });
            let snippet = json!({"env": env});
            (env, vec![json!({"path": config_path.display().to_string(), "format": "json", "content": snippet})])
        }
    }
}

pub async fn verify_handler(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let client = value.get("client").and_then(Value::as_str).unwrap_or("delta").to_string();
    let configured_url = gateway_url(&state).unwrap_or_else(|_| state.gateway_url.clone());
    if let Some(requested) = value.get("gatewayUrl").and_then(Value::as_str) {
        if requested.trim().trim_end_matches('/') != configured_url.trim_end_matches('/') {
            return error_response(StatusCode::BAD_REQUEST, "INVALID_GATEWAY_URL", &request_id.0);
        }
    }
    if let Some(requested) = value.get("apiKey").and_then(Value::as_str) {
        if gateway_key(&state) != Some(requested) {
            return error_response(StatusCode::FORBIDDEN, "INVALID_GATEWAY_KEY", &request_id.0);
        }
    }
    let url = configured_url;
    let key = gateway_key(&state).unwrap_or("").to_string();
    if key.is_empty() {
        return error_response(StatusCode::BAD_REQUEST, "GATEWAY_KEY_MISSING", &request_id.0);
    }
    let runtime = state.runtime();
    let http = runtime.transport.client();
    let target = format!("{}/v1/models", url.trim_end_matches('/'));
    let result = http
        .get(&target)
        .bearer_auth(key)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await;
    match result {
        Ok(response) if response.status().is_success() => axum::Json(json!({
            "verified": true,
            "client": client,
            "gatewayUrl": url.trim_end_matches('/'),
            "modelsEndpoint": target,
        }))
        .into_response(),
        Ok(response) => axum::Json(json!({
            "verified": false,
            "client": client,
            "code": "AUTH_OR_ENDPOINT_FAILED",
            "status": response.status().as_u16(),
        }))
        .into_response(),
        Err(error) => axum::Json(json!({
            "verified": false,
            "client": client,
            "code": "CONNECTION_FAILED",
            "message": error.to_string(),
        }))
        .into_response(),
    }
}

fn journal_path(state: &AppState, client: &str) -> PathBuf {
    state.data_dir.join("wiring").join(format!("{client}.json"))
}

fn sha256(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

fn apply_minimal_edit(path: &Path, format: &str, payload: &Value) -> Result<Vec<u8>, &'static str> {
    let existing = std::fs::read(path).unwrap_or_default();
    match format {
        "toml" => {
            let addition = payload["content"].as_str().unwrap_or("");
            let text = String::from_utf8_lossy(&existing).to_string();
            let mut kept = Vec::new();
            let mut skip = false;
            let mut in_top_level = true;
            for line in text.lines() {
                if line.trim() == "[model_providers.baton]" {
                    skip = true;
                    continue;
                }
                if skip && line.starts_with('[') {
                    skip = false;
                }
                if skip {
                    continue;
                }
                if line.starts_with('[') {
                    in_top_level = false;
                }
                if in_top_level
                    && (line.starts_with("model = ") || line.starts_with("model_provider = "))
                {
                    continue;
                }
                kept.push(line);
            }
            let mut text = kept.join("\n");
            if !text.trim().is_empty() {
                text.push('\n');
            }
            text.push_str(addition);
            Ok(text.into_bytes())
        }
        _ => {
            let mut document: Value = if existing.is_empty() {
                json!({})
            } else {
                serde_json::from_slice(&existing).map_err(|_| "INVALID_CLIENT_CONFIG")?
            };
            let patch = payload["content"].as_object().ok_or("INVALID_CLIENT_CONFIG")?;
            let object = document.as_object_mut().ok_or("INVALID_CLIENT_CONFIG")?;
            for (key, value) in patch {
                if key == "env" {
                    let env = object
                        .entry("env")
                        .or_insert_with(|| json!({}))
                        .as_object_mut()
                        .ok_or("INVALID_CLIENT_CONFIG")?;
                    if let Some(patch_env) = value.as_object() {
                        for (env_key, env_value) in patch_env {
                            env.insert(env_key.clone(), env_value.clone());
                        }
                    }
                } else {
                    object.insert(key.clone(), value.clone());
                }
            }
            serde_json::to_vec_pretty(&document).map_err(|_| "INVALID_CLIENT_CONFIG")
        }
    }
}

pub async fn apply_handler(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if docker_delivery() {
        return error_response(StatusCode::CONFLICT, "HOST_CONFIG_UNAVAILABLE", &request_id.0);
    }
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let client = value.get("client").and_then(Value::as_str).unwrap_or("");
    let Some((_, _, relative)) = client_spec(client) else {
        return error_response(StatusCode::BAD_REQUEST, "UNSUPPORTED_CLIENT", &request_id.0);
    };
    let config = generate_from_state(&state, client, &wiring_home().join(relative), &request_id.0);
    let Some((payload, format)) = config else {
        return error_response(StatusCode::UNPROCESSABLE_ENTITY, "NO_MODEL_AVAILABLE", &request_id.0);
    };
    let path = wiring_home().join(relative);
    let original = std::fs::read(&path).unwrap_or_default();
    let updated = match apply_minimal_edit(&path, format, &payload) {
        Ok(bytes) => bytes,
        Err(code) => return error_response(StatusCode::UNPROCESSABLE_ENTITY, code, &request_id.0),
    };
    let backup = path.with_extension(format!(
        "baton-backup-{}.bak",
        now_millis()
    ));
    if !original.is_empty() && atomic_write(&backup, &original, true).is_err() {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "BACKUP_FAILED", &request_id.0);
    }
    if let Err(_) = atomic_write(&path, &updated, true) {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "APPLY_FAILED", &request_id.0);
    }
    let journal = json!({
        "client": client,
        "path": path.display().to_string(),
        "backup": if original.is_empty() { Value::Null } else { json!(backup.display().to_string()) },
        "appliedSha256": sha256(&updated),
    });
    let _ = atomic_write(&journal_path(&state, client), journal.to_string().as_bytes(), true);
    axum::Json(json!({
        "applied": true,
        "client": client,
        "path": path.display().to_string(),
        "backupPath": if original.is_empty() { Value::Null } else { json!(backup.display().to_string()) },
        "preview": String::from_utf8_lossy(&updated).to_string(),
    }))
    .into_response()
}

pub async fn restore_handler(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if docker_delivery() {
        return error_response(StatusCode::CONFLICT, "HOST_CONFIG_UNAVAILABLE", &request_id.0);
    }
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let client = value.get("client").and_then(Value::as_str).unwrap_or("");
    let Some((_, _, relative)) = client_spec(client) else {
        return error_response(StatusCode::BAD_REQUEST, "UNSUPPORTED_CLIENT", &request_id.0);
    };
    let journal_path = journal_path(&state, client);
    let Ok(raw) = std::fs::read_to_string(&journal_path) else {
        return error_response(StatusCode::NOT_FOUND, "WIRING_NOT_APPLIED", &request_id.0);
    };
    let Ok(journal) = serde_json::from_str::<Value>(&raw) else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "INVALID_WIRING_JOURNAL", &request_id.0);
    };
    let path = PathBuf::from(journal["path"].as_str().unwrap_or(&wiring_home().join(relative).display().to_string()));
    let current = std::fs::read(&path).unwrap_or_default();
    if journal["appliedSha256"].as_str() != Some(sha256(&current).as_str()) {
        return error_response(StatusCode::CONFLICT, "CONFIG_MODIFIED_EXTERNALLY", &request_id.0);
    }
    let backup = match journal.get("backup").and_then(Value::as_str) {
        Some(backup) => PathBuf::from(backup),
        None => {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(&journal_path);
            return axum::Json(json!({"restored": true})).into_response();
        }
    };
    let Ok(original) = std::fs::read(&backup) else {
        return error_response(StatusCode::NOT_FOUND, "BACKUP_MISSING", &request_id.0);
    };
    if atomic_write(&path, &original, true).is_err() {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "RESTORE_FAILED", &request_id.0);
    }
    let _ = std::fs::remove_file(&journal_path);
    axum::Json(json!({"restored": true})).into_response()
}

fn generate_from_state(
    state: &AppState,
    client: &str,
    path: &Path,
    request_id: &str,
) -> Option<(Value, &'static str)> {
    let url = gateway_url(state).ok()?;
    let key = gateway_key(state)?;
    let model = default_model(state)?;
    let (env, files) = generate_config(client, &url, key, &model, path);
    let format = if client == "codex" { "toml" } else { "json" };
    let _ = (env, request_id);
    files.first().cloned().map(|payload| (payload, format))
}
