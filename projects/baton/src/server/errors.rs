use crate::config::Protocol;
use crate::core::protocol;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn json_error(
    status: StatusCode,
    code: &str,
    params: BTreeMap<String, Value>,
    request_id: &str,
) -> Response {
    let body = json!({
        "code": code,
        "params": params,
        "request_id": request_id,
    });
    let mut response = (status, axum::Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(request_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}

pub fn simple_error(status: StatusCode, code: &str, request_id: &str) -> Response {
    json_error(status, code, BTreeMap::new(), request_id)
}

pub fn protocol_error_response(
    protocol: Protocol,
    status: u16,
    code: &str,
    message: &str,
    request_id: &str,
) -> Response {
    let status_code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    let body = protocol::error_body(protocol, status, code, message);
    let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
    let mut response = Response::builder()
        .status(status_code)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    if let Ok(value) = HeaderValue::from_str(request_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}

pub fn internal_error(request_id: &str) -> Response {
    simple_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "INTERNAL_ERROR",
        request_id,
    )
}
