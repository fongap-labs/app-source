use axum::body::Body;
use axum::http::{HeaderMap, header};
use bytes::Bytes;
use futures_util::StreamExt;

pub enum BodyError {
    TooLarge,
    ReadFailed,
}

pub enum JsonBodyError {
    TooLarge,
    InvalidJson,
    Missing,
    ReadFailed,
}

pub async fn read_limited(body: Body, max_bytes: usize) -> Result<Bytes, BodyError> {
    let mut stream = body.into_data_stream();
    let mut output = Vec::new();
    while let Some(frame) = stream.next().await {
        match frame {
            Ok(chunk) => {
                if output.len().saturating_add(chunk.len()) > max_bytes {
                    return Err(BodyError::TooLarge);
                }
                output.extend_from_slice(&chunk);
            }
            Err(_) => return Err(BodyError::ReadFailed),
        }
    }
    Ok(Bytes::from(output))
}

pub fn is_json_content_type(headers: &HeaderMap) -> bool {
    let Some(value) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    value
        .split(';')
        .next()
        .map(|part| part.trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false)
}

pub async fn read_json_body(
    headers: &HeaderMap,
    body: Body,
    max_bytes: usize,
) -> Result<serde_json::Value, JsonBodyError> {
    if !is_json_content_type(headers) {
        return Err(JsonBodyError::InvalidJson);
    }
    let raw = match read_limited(body, max_bytes).await {
        Ok(bytes) => bytes,
        Err(BodyError::TooLarge) => return Err(JsonBodyError::TooLarge),
        Err(BodyError::ReadFailed) => return Err(JsonBodyError::ReadFailed),
    };
    if raw.is_empty() {
        return Err(JsonBodyError::Missing);
    }
    serde_json::from_slice(&raw).map_err(|_| JsonBodyError::InvalidJson)
}
