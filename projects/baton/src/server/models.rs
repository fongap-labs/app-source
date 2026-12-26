use crate::app::{AppState, RequestId};
use crate::config::{Config, ModelConfig, validate_identifier};
use crate::server::admin::{commit_config, model_catalog, parse_admin_json};
use crate::server::errors::simple_error;
use crate::server::providers::{saved_config, test_upstream};
use axum::body::Body;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::sync::Arc;

pub async fn models_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let config = saved_config(&state);
    let models = model_catalog(&config).into_iter().map(|mut entry| {
        let id = entry["id"].as_str().unwrap_or_default();
        let enabled = !config.is_model_disabled(id);
        let is_default = config.default_model.as_deref() == Some(id);
        let upstreams = entry["upstreams"].clone();
        if let Some(object) = entry.as_object_mut() {
            object.insert("enabled".to_string(), json!(enabled));
            object.insert("isDefault".to_string(), json!(is_default));
            object.insert("sourceUpstreams".to_string(), upstreams);
        }
        entry
    }).collect::<Vec<_>>();
    axum::Json(json!({
        "models": models,
        "aliases": config.effective_aliases(),
        "defaultModel": config.default_model,
    }))
    .into_response()
}

fn invalid(path: &str, message: &str, request_id: &str) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        axum::Json(json!({
            "code": "INVALID_MODEL",
            "error": {"path": path, "message": message},
            "request_id": request_id,
        })),
    )
        .into_response()
}

pub async fn model_create(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let Some(id) = value.get("id").and_then(Value::as_str).map(str::trim).filter(|id| !id.is_empty()) else {
        return invalid("id", "model id is required", &request_id.0);
    };
    let mut config = saved_config(&state);
    if config.models.iter().any(|entry| entry.id == id) {
        return simple_error(StatusCode::CONFLICT, "MODEL_EXISTS", &request_id.0);
    }
    config.models.push(match model_from_value(&value, id, &request_id.0) {
        Ok(model) => model,
        Err(response) => return response,
    });
    if value.get("default").and_then(Value::as_bool) == Some(true) {
        config.default_model = Some(id.to_string());
    }
    commit_or_error(&state, config, &request_id.0)
}

pub async fn model_update(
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
    let updated = match model_from_value(&value, &id, &request_id.0) {
        Ok(model) => model,
        Err(response) => return response,
    };
    if let Some(index) = config.models.iter().position(|entry| entry.id == id) {
        config.models[index] = updated;
    } else {
        config.models.push(updated);
    }
    if let Some(default) = value.get("default").and_then(Value::as_bool) {
        if default {
            config.default_model = Some(id.clone());
        } else if config.default_model.as_deref() == Some(id.as_str()) {
            config.default_model = None;
        }
    }
    commit_or_error(&state, config, &request_id.0)
}

pub async fn model_delete(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Response {
    let mut config = saved_config(&state);
    if !config.models.iter().any(|entry| entry.id == id) {
        return simple_error(StatusCode::NOT_FOUND, "MODEL_NOT_FOUND", &request_id.0);
    }
    config.models.retain(|entry| entry.id != id);
    config.model_aliases.retain(|_, target| target != &id);
    if config.default_model.as_deref() == Some(id.as_str()) {
        config.default_model = None;
    }
    commit_or_error(&state, config, &request_id.0)
}

pub async fn model_discover(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let value = match parse_admin_json(&headers, body, state.max_request_bytes(), &request_id.0).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let Some(upstream_id) = value.get("upstreamId").and_then(Value::as_str) else {
        return simple_error(StatusCode::BAD_REQUEST, "INVALID_REQUEST", &request_id.0);
    };
    let config = saved_config(&state);
    let Some(upstream) = config.upstreams.iter().find(|item| item.id == upstream_id) else {
        return simple_error(StatusCode::NOT_FOUND, "PROVIDER_NOT_FOUND", &request_id.0);
    };
    let response = test_upstream(&state, upstream, &json!({})).await;
    let apply = value.get("apply").and_then(Value::as_bool).unwrap_or(false);
    if !apply {
        return response;
    }
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, state.max_request_bytes())
        .await
        .unwrap_or_default();
    let result: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    if result["status"] != "ok" {
        return axum::response::Response::from_parts(parts, axum::body::Body::from(bytes));
    }
    let discovered = result["models"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(ToString::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut config = config;
    if let Some(upstream) = config.upstreams.iter_mut().find(|item| item.id == upstream_id) {
        for model in discovered {
            if !upstream.models.contains(&model) {
                upstream.models.push(model);
            }
        }
    }
    return match commit_config(&state, config, None, &request_id.0) {
        Ok(mut payload) => {
            if let Some(object) = payload.as_object_mut() {
                object.insert("discovered".to_string(), result["models"].clone());
            }
            axum::Json(payload).into_response()
        }
        Err((status, payload)) => (status, axum::Json(payload)).into_response(),
    };
}

pub async fn model_test(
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
    let config = saved_config(&state);
    let Some(upstream) = config.upstreams.iter().find(|item| item.models.iter().any(|model| model == &id)) else {
        return simple_error(StatusCode::NOT_FOUND, "MODEL_NOT_FOUND", &request_id.0);
    };
    let mut request = value;
    if let Some(object) = request.as_object_mut() {
        object.insert("model".to_string(), json!(id));
    }
    test_upstream(&state, upstream, &request).await
}

fn model_from_value(value: &Value, id: &str, request_id: &str) -> Result<ModelConfig, Response> {
    if validate_identifier(id, "id").is_err() && !id.contains('/') && !id.contains(':') {
        return Err(invalid("id", "invalid model id", request_id));
    }
    let aliases = value
        .get("aliases")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| entry.as_str().map(str::trim))
                .filter(|entry| !entry.is_empty())
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(ModelConfig {
        id: id.to_string(),
        aliases,
        display_name: value
            .get("displayName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(ToString::to_string),
        capabilities: value
            .get("capabilities")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|entry| entry.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        enabled: value.get("enabled").and_then(Value::as_bool).unwrap_or(true),
    })
}

fn commit_or_error(state: &Arc<AppState>, config: Config, request_id: &str) -> Response {
    match commit_config(state, config, None, request_id) {
        Ok(payload) => axum::Json(payload).into_response(),
        Err((status, payload)) => (status, axum::Json(payload)).into_response(),
    }
}
