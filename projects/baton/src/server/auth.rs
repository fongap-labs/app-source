use crate::app::{AppState, RequestId};
use crate::config::Protocol;
use crate::server::errors::{protocol_error_response, simple_error};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminAuthMethod {
    Bearer,
    Cookie,
    #[cfg(feature = "desktop-ui")]
    Client,
}

pub async fn require_admin(
    State(state): State<Arc<AppState>>,
    mut request: Request,
    next: Next,
) -> Response {
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map(|entry| entry.0.clone())
        .unwrap_or_default();
    let headers = request.headers().clone();
    let (method, session_token) = match authenticate_admin(&state, &headers) {
        Some(AuthOutcome::Bearer) => (AdminAuthMethod::Bearer, None),
        Some(AuthOutcome::Cookie(token)) => (AdminAuthMethod::Cookie, Some(token)),
        #[cfg(feature = "desktop-ui")]
        Some(AuthOutcome::Client) => (AdminAuthMethod::Client, None),
        None => return simple_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", &request_id),
    };
    if method != AdminAuthMethod::Bearer
        && !matches!(request.method().as_str(), "GET" | "HEAD" | "OPTIONS")
    {
        let csrf_ok = request
            .headers()
            .get("x-baton-csrf")
            .and_then(|value| value.to_str().ok())
            == Some("1");
        if !csrf_ok {
            return simple_error(StatusCode::FORBIDDEN, "CSRF_REQUIRED", &request_id);
        }
    }
    request.extensions_mut().insert(method);
    if let Some(token) = session_token {
        request
            .extensions_mut()
            .insert(crate::server::auth::SessionToken(token));
    }
    next.run(request).await
}

#[derive(Clone)]
pub struct SessionToken(pub String);

enum AuthOutcome {
    Bearer,
    Cookie(String),
    #[cfg(feature = "desktop-ui")]
    Client,
}

pub fn is_admin_authenticated(state: &AppState, headers: &HeaderMap) -> bool {
    authenticate_admin(state, headers).is_some()
}

fn authenticate_admin(state: &AppState, headers: &HeaderMap) -> Option<AuthOutcome> {
    #[cfg(feature = "desktop-ui")]
    if let Some(token) = headers
        .get("x-baton-client")
        .and_then(|value| value.to_str().ok())
    {
        if state.validate_client_token(token) {
            return Some(AuthOutcome::Client);
        }
    }
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    {
        if let Some(token) = value.strip_prefix("Bearer ") {
            if state.validate_admin_token(token.trim()) {
                return Some(AuthOutcome::Bearer);
            }
        }
    }
    if let Some(cookie) = headers
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
    {
        if let Some(token) = cookie_token(cookie, "baton_session") {
            if state.validate_session(&token) {
                return Some(AuthOutcome::Cookie(token));
            }
        }
    }
    None
}

pub fn cookie_token(cookie: &str, name: &str) -> Option<String> {
    for part in cookie.split(';') {
        let trimmed = part.trim();
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        if key.trim() == name {
            let value = value.trim();
            if !value.is_empty() && value.len() <= 256 {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub fn request_gateway_key(headers: &HeaderMap, query_key: Option<&str>) -> Option<String> {
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    {
        if let Some(token) = value.strip_prefix("Bearer ") {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    for name in ["x-api-key", "x-goog-api-key"] {
        if let Some(value) = headers.get(name).and_then(|value| value.to_str().ok()) {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    query_key
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

pub fn authorize_gateway(
    state: &AppState,
    headers: &HeaderMap,
    query_key: Option<&str>,
    protocol: Protocol,
    request_id: &str,
) -> Option<Response> {
    if state.gateway_keys.is_empty() {
        return None;
    }
    let key = request_gateway_key(headers, query_key);
    match key {
        Some(key) if state.validate_gateway_key(&key) => None,
        _ => Some(protocol_error_response(
            protocol,
            401,
            "UNAUTHORIZED",
            "Invalid or missing gateway key.",
            request_id,
        )),
    }
}
