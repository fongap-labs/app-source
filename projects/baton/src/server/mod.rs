pub mod admin;
pub mod analytics;
pub mod assets;
pub mod auth;
pub mod body;
pub mod errors;
pub mod gateway;
pub mod models;
pub mod providers;
pub mod security;
pub mod subscriptions;
pub mod wiring;

use crate::app::{AppState, RequestId};
use crate::config::Protocol;
use crate::server::errors::{protocol_error_response, simple_error};
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

pub fn build_router(state: Arc<AppState>) -> Router {
    let admin = Router::new()
        .route("/state", get(admin::state_handler))
        .route("/usage", get(analytics::usage_handler))
        .route("/diagnostics", get(analytics::diagnostics_handler))
        .route("/config/export", get(analytics::export_handler))
        .route("/logs", get(admin::logs_handler))
        .route("/models", get(models::models_handler).post(models::model_create))
        .route("/models/discover", post(models::model_discover))
        .route(
            "/models/{id}",
            put(models::model_update).delete(models::model_delete),
        )
        .route("/models/{id}/test", post(models::model_test))
        .route("/providers", get(providers::providers_handler).post(providers::provider_create))
        .route("/presets", get(providers::presets_handler))
        .route("/providers/test", post(providers::provider_test))
        .route(
            "/providers/{id}",
            put(providers::provider_update).delete(providers::provider_delete),
        )
        .route("/providers/{id}/key", delete(providers::provider_delete_key))
        .route("/providers/{id}/duplicate", post(providers::provider_duplicate))
        .route("/providers/{id}/test", post(providers::provider_test_saved))
        .route("/route-preview", post(admin::route_preview))
        .route("/mask-preview", post(admin::mask_preview))
        .route("/agent-config", post(admin::agent_config))
        .route("/config", get(admin::config_get).put(admin::config_put))
        .route("/config/validate", post(admin::config_validate))
        .route("/config/restore", post(admin::config_restore))
        .route("/config/status", get(admin::config_status))
        .route("/restart", post(admin::restart))
        .route("/subscriptions/providers", get(subscriptions::providers_handler))
        .route("/subscriptions/login/start", post(subscriptions::login_start))
        .route("/subscriptions/login/status", get(subscriptions::login_status))
        .route("/subscriptions/login/cancel", post(subscriptions::login_cancel))
        .route("/subscriptions", get(subscriptions::list_subscriptions))
        .route("/subscriptions/{id}/{action}", post(subscriptions::subscription_action))
        .route("/wiring/detect", get(wiring::detect_handler))
        .route("/wiring/config", post(wiring::config_handler))
        .route("/wiring/verify", post(wiring::verify_handler))
        .route("/wiring/apply", post(wiring::apply_handler))
        .route("/wiring/restore", post(wiring::restore_handler))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_admin,
        ));
    Router::new()
        .route("/", get(index_handler))
        .route("/healthz", get(healthz))
        .route(
            "/api/session",
            get(admin::session_status)
                .post(admin::login)
                .delete(admin::logout),
        )
        .nest("/api", admin)
        .route("/v1/chat/completions", post(gateway::openai_chat))
        .route("/v1/responses", post(gateway::openai_responses))
        .route("/v1/messages", post(gateway::anthropic_messages))
        .route("/v1/models", get(gateway::openai_models))
        .route("/v1beta/models", get(gateway::gemini_models))
        .route(
            "/v1beta/models/{model_action}",
            post(gateway::gemini_generate),
        )
        .fallback(fallback)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            security::security_middleware,
        ))
        .layer(DefaultBodyLimit::max(state.max_request_bytes()))
        .with_state(state)
}

async fn healthz() -> Response {
    let payload = serde_json::json!({
        "status": "ok",
        "service": "baton",
        "version": crate::config::APP_VERSION,
    });
    let bytes = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn index_handler(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    uri: Uri,
) -> Response {
    let Some((bytes, content_type)) = assets::index_html() else {
        return simple_error(StatusCode::INTERNAL_SERVER_ERROR, "ASSET_MISSING", "none");
    };
    #[cfg(feature = "desktop-ui")]
    let client_token = {
        let token = uri
            .query()
            .into_iter()
            .flat_map(|query| url::form_urlencoded::parse(query.as_bytes()))
            .find(|(name, _)| name == "client_token")
            .map(|(_, value)| value.into_owned());
        match token {
            Some(token) if !state.validate_client_token(&token) => {
                return simple_error(StatusCode::FORBIDDEN, "CLIENT_ONLY", &request_id.0);
            }
            Some(token) => token,
            None if crate::app::is_loopback_host(&state.listen_host) => String::new(),
            None => return simple_error(StatusCode::FORBIDDEN, "CLIENT_ONLY", &request_id.0),
        }
    };
    #[cfg(not(feature = "desktop-ui"))]
    let client_token = {
        let _ = (state, request_id, uri);
        String::new()
    };
    let html = String::from_utf8_lossy(bytes).replace("__BATON_CLIENT_TOKEN__", &client_token);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(html))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn method_not_allowed(
    State(_state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    _method: Method,
    uri: Uri,
) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path == "/api" {
        return simple_error(
            StatusCode::METHOD_NOT_ALLOWED,
            "METHOD_NOT_ALLOWED",
            &request_id.0,
        );
    }
    if path.starts_with("/v1beta/") {
        return protocol_error_response(
            Protocol::Gemini,
            405,
            "METHOD_NOT_ALLOWED",
            "Method not allowed.",
            &request_id.0,
        );
    }
    if path == "/v1/messages" {
        return protocol_error_response(
            Protocol::Anthropic,
            405,
            "METHOD_NOT_ALLOWED",
            "Method not allowed.",
            &request_id.0,
        );
    }
    if path.starts_with("/v1/") {
        return protocol_error_response(
            Protocol::Openai,
            405,
            "METHOD_NOT_ALLOWED",
            "Method not allowed.",
            &request_id.0,
        );
    }
    simple_error(
        StatusCode::METHOD_NOT_ALLOWED,
        "METHOD_NOT_ALLOWED",
        &request_id.0,
    )
}

async fn fallback(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    method: Method,
    uri: Uri,
) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path == "/api" {
        return simple_error(StatusCode::NOT_FOUND, "NOT_FOUND", &request_id.0);
    }
    if path.starts_with("/v1/") {
        return protocol_error_response(
            Protocol::Openai,
            404,
            "NOT_FOUND",
            "Endpoint not found.",
            &request_id.0,
        );
    }
    if path.starts_with("/v1beta/") {
        return protocol_error_response(
            Protocol::Gemini,
            404,
            "NOT_FOUND",
            "Endpoint not found.",
            &request_id.0,
        );
    }
    if method != Method::GET && method != Method::HEAD {
        return simple_error(
            StatusCode::METHOD_NOT_ALLOWED,
            "METHOD_NOT_ALLOWED",
            &request_id.0,
        );
    }
    if let Some((bytes, content_type)) = assets::asset(path) {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    let _ = &state;
    let mut response = (StatusCode::NOT_FOUND, "Not Found").into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

pub async fn serve(listener: TcpListener, state: Arc<AppState>) -> Result<(), String> {
    let app = build_router(state.clone());
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    let background_state = state.clone();
    let background = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let current = background_state.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = current.persist_ledger_if_dirty();
                    }).await;
                }
                _ = shutdown_rx.changed() => {
                    break;
                }
            }
        }
    });
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await;
    let _ = shutdown_tx.send(true);
    let _ = background.await;
    let flush_state = state.clone();
    let _ = tokio::task::spawn_blocking(move || flush_state.flush_ledger()).await;
    result.map_err(|error| error.to_string())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
