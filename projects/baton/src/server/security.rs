use crate::app::{AppState, RequestId, random_hex};
use crate::server::errors::simple_error;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use std::collections::BTreeSet;
use std::sync::Arc;
use url::Url;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; font-src 'self'; form-action 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

pub async fn security_middleware(
    State(state): State<Arc<AppState>>,
    mut request: Request,
    next: Next,
) -> Response {
    let request_id = random_hex(8);
    let host_header = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(ToString::to_string);
    if !host_allowed(&state, host_header.as_deref()) {
        return security_reject(StatusCode::FORBIDDEN, "INVALID_HOST", &request_id);
    }
    let path = request.uri().path().to_string();
    let sensitive =
        path.starts_with("/api/") || path.starts_with("/v1/") || path.starts_with("/v1beta/");
    if !origin_allowed(&state, request.headers(), host_header.as_deref()) {
        return security_reject(StatusCode::FORBIDDEN, "INVALID_ORIGIN", &request_id);
    }
    if sensitive {
        if let Some(site) = request
            .headers()
            .get("sec-fetch-site")
            .and_then(|value| value.to_str().ok())
        {
            if site != "same-origin" && site != "none" {
                return security_reject(StatusCode::FORBIDDEN, "INVALID_ORIGIN", &request_id);
            }
        }
    }
    request
        .extensions_mut()
        .insert(RequestId(request_id.clone()));
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    if let Ok(value) = header::HeaderValue::from_str(&request_id) {
        headers.insert("x-request-id", value);
    }
    headers.insert(
        "x-content-type-options",
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "referrer-policy",
        header::HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(CSP),
    );
    headers.insert("x-frame-options", header::HeaderValue::from_static("DENY"));
    if sensitive && !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
    }
    response
}

fn security_reject(status: StatusCode, code: &str, request_id: &str) -> Response {
    simple_error(status, code, request_id)
}

pub fn host_allowed(state: &AppState, host_header: Option<&str>) -> bool {
    let Some(host_header) = host_header else {
        return false;
    };
    let Some((host_name, port)) = split_host(host_header) else {
        return false;
    };
    if port == Some(0) {
        return false;
    }
    let allowed = normalized_allowed_hosts(state);
    allowed.contains(&host_name)
}

pub fn origin_allowed(state: &AppState, headers: &HeaderMap, host_header: Option<&str>) -> bool {
    let Some(host_header) = host_header else {
        return false;
    };
    let Some((host_name, host_port)) = split_host(host_header) else {
        return false;
    };
    if let Some(origin) = headers.get(header::ORIGIN) {
        let Ok(origin_value) = origin.to_str() else {
            return false;
        };
        let Ok(origin_url) = Url::parse(origin_value) else {
            return false;
        };
        if !matches!(origin_url.scheme(), "http" | "https") {
            return false;
        }
        let Some(origin_host) = origin_url.host_str() else {
            return false;
        };
        let origin_host = origin_host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        if origin_host != host_name || !normalized_allowed_hosts(state).contains(&origin_host) {
            return false;
        }
        let origin_port = origin_url.port();
        match (origin_port, host_port) {
            (Some(left), Some(right)) if left != right => return false,
            (Some(port), None) | (None, Some(port)) if port != 80 && port != 443 => return false,
            _ => {}
        }
    }
    true
}

pub fn normalized_allowed_hosts(state: &AppState) -> BTreeSet<String> {
    state
        .runtime()
        .config
        .server
        .allowed_hosts
        .iter()
        .map(|entry| normalize_host_name(entry))
        .collect()
}

fn normalize_host_name(value: &str) -> String {
    let lowered = value.trim().to_ascii_lowercase();
    if lowered.starts_with('[') && lowered.ends_with(']') {
        lowered[1..lowered.len() - 1].to_string()
    } else {
        lowered
    }
}

pub fn split_host(value: &str) -> Option<(String, Option<u16>)> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 255
        || trimmed.contains('/')
        || trimmed.contains('@')
        || trimmed.contains(char::is_whitespace)
    {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let end = rest.find(']')?;
        let name = &rest[..end];
        if name.is_empty()
            || !name.chars().all(|character| {
                character.is_ascii_hexdigit() || character == ':' || character == '.'
            })
        {
            return None;
        }
        let tail = &rest[end + 1..];
        let port = if tail.is_empty() {
            None
        } else {
            let port_text = tail.strip_prefix(':')?;
            Some(port_text.parse::<u16>().ok()?)
        };
        return Some((name.to_ascii_lowercase(), port));
    }
    if let Some((name, port_text)) = trimmed.rsplit_once(':') {
        if name.contains(':') {
            return None;
        }
        let port = port_text.parse::<u16>().ok()?;
        if name.is_empty() {
            return None;
        }
        return Some((name.to_ascii_lowercase(), Some(port)));
    }
    let valid = trimmed
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '.' || character == '-');
    if !valid {
        return None;
    }
    Some((trimmed.to_ascii_lowercase(), None))
}
