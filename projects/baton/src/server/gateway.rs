use crate::app::{AppState, RequestId};
use crate::config::Protocol;
use crate::core::protocol::{self, ParseOptions, TokenUsage};
use crate::core::routing::{RouteError, RuntimeRouter};
use crate::forward::sse::{self, SseBuffer};
use crate::forward::{ForwardBody, ForwardError, ForwardInput, ForwardSuccess};
use crate::privacy::{Masker, StreamUnmasker};
use crate::server::auth::authorize_gateway;
use crate::server::body::{BodyError, is_json_content_type, read_limited};
use crate::server::errors::protocol_error_response;
use crate::storage::{RequestLog, now_millis};
use axum::Extension;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

const MAX_SSE_EVENT_BYTES: usize = 2 * 1024 * 1024;

struct RequestMetaGuard {
    state: Arc<AppState>,
    id: String,
}

impl Drop for RequestMetaGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.state.request_meta.lock() {
            map.remove(&self.id);
        }
    }
}

struct InboundOptions<'a> {
    protocol: Protocol,
    path: &'a str,
    model_hint: Option<&'a str>,
    stream_hint: Option<bool>,
    query_key: Option<&'a str>,
    responses_api: bool,
}

pub async fn openai_responses(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    handle_inbound(
        state,
        request_id.0,
        headers,
        body,
        InboundOptions {
            protocol: Protocol::Openai,
            path: "/v1/responses",
            model_hint: None,
            stream_hint: None,
            query_key: None,
            responses_api: true,
        },
    )
    .await
}

pub async fn openai_chat(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    handle_inbound(
        state,
        request_id.0,
        headers,
        body,
        InboundOptions {
            protocol: Protocol::Openai,
            path: "/v1/chat/completions",
            model_hint: None,
            stream_hint: None,
            query_key: None,
            responses_api: false,
        },
    )
    .await
}

pub async fn anthropic_messages(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    handle_inbound(
        state,
        request_id.0,
        headers,
        body,
        InboundOptions {
            protocol: Protocol::Anthropic,
            path: "/v1/messages",
            model_hint: None,
            stream_hint: None,
            query_key: None,
            responses_api: false,
        },
    )
    .await
}

pub async fn gemini_generate(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Path(model_action): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some((model, action)) = model_action.rsplit_once(':') else {
        return protocol_error_response(
            Protocol::Gemini,
            404,
            "NOT_FOUND",
            "Model action is missing.",
            &request_id.0,
        );
    };
    let stream = match action {
        "generateContent" => false,
        "streamGenerateContent" => true,
        _ => {
            return protocol_error_response(
                Protocol::Gemini,
                400,
                "UNSUPPORTED_FEATURE",
                "Unsupported Gemini method.",
                &request_id.0,
            );
        }
    };
    handle_inbound(
        state,
        request_id.0,
        headers,
        body,
        InboundOptions {
            protocol: Protocol::Gemini,
            path: "/v1beta/models",
            model_hint: Some(model),
            stream_hint: Some(stream),
            query_key: query.get("key").map(String::as_str),
            responses_api: false,
        },
    )
    .await
}

pub async fn openai_models(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) =
        authorize_gateway(&state, &headers, None, Protocol::Openai, &request_id.0)
    {
        return response;
    }
    if !state.is_configured() {
        return protocol_error_response(
            Protocol::Openai,
            503,
            "GATEWAY_NOT_CONFIGURED",
            "Gateway is not configured.",
            &request_id.0,
        );
    }
    let data = state
        .runtime()
        .config
        .all_models()
        .into_iter()
        .map(|model| {
            json!({
                "id": model,
                "object": "model",
                "created": 0,
                "owned_by": "baton",
            })
        })
        .collect::<Vec<_>>();
    json_response(200, json!({"object": "list", "data": data}))
}

pub async fn gemini_models(
    State(state): State<Arc<AppState>>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if let Some(response) = authorize_gateway(
        &state,
        &headers,
        query.get("key").map(String::as_str),
        Protocol::Gemini,
        &request_id.0,
    ) {
        return response;
    }
    if !state.is_configured() {
        return protocol_error_response(
            Protocol::Gemini,
            503,
            "GATEWAY_NOT_CONFIGURED",
            "Gateway is not configured.",
            &request_id.0,
        );
    }
    let models = state
        .runtime()
        .config
        .all_models()
        .into_iter()
        .map(|model| {
            json!({
                "name": format!("models/{model}"),
                "displayName": model,
                "supportedGenerationMethods": ["generateContent", "streamGenerateContent"],
            })
        })
        .collect::<Vec<_>>();
    json_response(200, json!({"models": models}))
}

async fn handle_inbound(
    state: Arc<AppState>,
    request_id: String,
    headers: HeaderMap,
    body: Body,
    options: InboundOptions<'_>,
) -> Response {
    let protocol = options.protocol;
    if !state.is_configured() {
        return protocol_error_response(
            protocol,
            503,
            "GATEWAY_NOT_CONFIGURED",
            "Gateway is not configured.",
            &request_id,
        );
    }
    if let Some(response) =
        authorize_gateway(&state, &headers, options.query_key, protocol, &request_id)
    {
        return response;
    }
    if !is_json_content_type(&headers) {
        return protocol_error_response(
            protocol,
            415,
            "UNSUPPORTED_MEDIA_TYPE",
            "Content-Type must be application/json.",
            &request_id,
        );
    }
    let raw = match read_limited(body, state.max_request_bytes()).await {
        Ok(bytes) => bytes,
        Err(BodyError::TooLarge) => {
            return protocol_error_response(
                protocol,
                413,
                "PAYLOAD_TOO_LARGE",
                "Request body exceeds the configured limit.",
                &request_id,
            );
        }
        Err(BodyError::ReadFailed) => {
            return protocol_error_response(
                protocol,
                400,
                "INVALID_REQUEST",
                "Unable to read request body.",
                &request_id,
            );
        }
    };
    if raw.is_empty() {
        return protocol_error_response(
            protocol,
            400,
            "INVALID_JSON",
            "Request body is empty.",
            &request_id,
        );
    }
    let mut body_value: Value = match serde_json::from_slice(&raw) {
        Ok(value) => value,
        Err(_) => {
            return protocol_error_response(
                protocol,
                400,
                "INVALID_JSON",
                "Request body is not valid JSON.",
                &request_id,
            );
        }
    };
    let parse_options = ParseOptions {
        model_hint: options.model_hint,
        stream_hint: options.stream_hint,
    };
    let meta = match if options.responses_api {
        protocol::inspect_responses_request(&body_value)
    } else {
        protocol::inspect_request(protocol, &body_value, parse_options)
    } {
        Ok(meta) => meta,
        Err(error) => {
            return protocol_error_response(protocol, 400, error.code, &error.message, &request_id);
        }
    };
    let model = meta.model.trim().to_string();
    if model.is_empty() || model.chars().count() > state.runtime().config.limits.max_model_chars {
        return protocol_error_response(
            protocol,
            400,
            "INVALID_REQUEST",
            "Model name is invalid or too long.",
            &request_id,
        );
    }
    let mut masker: Option<Masker> = if state.runtime().config.privacy.enabled {
        Some(state.runtime().privacy.masker())
    } else {
        None
    };
    if let Some(masker) = masker.as_mut() {
        if masker.mask_json(&mut body_value).is_err() {
            return protocol_error_response(
                protocol,
                503,
                "MASKING_FAILED",
                "Request privacy masking failed.",
                &request_id,
            );
        }
    }
    if !RuntimeRouter::has_capability(&state.runtime().config, "api-gateway")
        || !RuntimeRouter::has_capability(&state.runtime().config, "smart-routing")
    {
        return protocol_error_response(
            protocol,
            403,
            "MISSING_ENTITLEMENT",
            "Member lacks the required capability.",
            &request_id,
        );
    }
    let session_key = crate::core::routing::extract_session_key(&body_value);
    if let Err(error) = state
        .router
        .ordered_candidates(&state.runtime().config, &model, session_key.as_deref())
    {
        return match error {
            RouteError::MissingEntitlement(_) => protocol_error_response(
                protocol,
                403,
                "MISSING_ENTITLEMENT",
                "Member lacks the required capability.",
                &request_id,
            ),
            RouteError::NoAvailableProvider => protocol_error_response(
                protocol,
                503,
                "NO_AVAILABLE_PROVIDER",
                "No provider is available for the requested model.",
                &request_id,
            ),
        };
    }
    let permit = match state.runtime().concurrency.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return protocol_error_response(
                protocol,
                503,
                "SERVER_BUSY",
                "Server concurrency limit reached.",
                &request_id,
            );
        }
    };
    let started = Instant::now();
    let stream = meta.stream;
    let _meta_guard = RequestMetaGuard {
        state: state.clone(),
        id: request_id.clone(),
    };
    let client = headers
        .get("x-baton-client")
        .or_else(|| headers.get(header::USER_AGENT))
        .and_then(|value| value.to_str().ok())
        .map(|value| value.chars().take(64).collect::<String>());
    if let Ok(mut map) = state.request_meta.lock() {
        map.insert(request_id.clone(), (client, None));
    }
    let runtime = state.runtime();
    let result = runtime
        .transport
        .execute(
            &runtime.config,
            &state.router,
            ForwardInput {
                inbound_protocol: protocol,
                masked_body: &body_value,
                stream,
                model_hint: &model,
                responses_api: options.responses_api,
                session_key: session_key.as_deref(),
                subscription_manager: Some(state.subscriptions.clone()),
            },
        )
        .await;
    let success = match result {
        Ok(success) => success,
        Err(ForwardError::Protocol(error)) => {
            let log = RequestLog {
                id: request_id.clone(),
                timestamp_ms: now_millis(),
                kind: "gateway".to_string(),
                method: "POST".to_string(),
                path: options.path.to_string(),
                model: Some(model.clone()),
                provider: None,
                status: 400,
                duration_ms: started.elapsed().as_millis() as u64,
                ttft_ms: None,
                input_tokens: 0,
                output_tokens: 0,
                stream,
                error_code: Some(error.code.to_string()),
            client: None,
            account: None,
            };
            record_request(&state, log);
            return protocol_error_response(protocol, 400, error.code, &error.message, &request_id);
        }
        Err(ForwardError::UpstreamUnavailable { .. }) => {
            let log = RequestLog {
                id: request_id.clone(),
                timestamp_ms: now_millis(),
                kind: "gateway".to_string(),
                method: "POST".to_string(),
                path: options.path.to_string(),
                model: Some(model.clone()),
                provider: None,
                status: 502,
                duration_ms: started.elapsed().as_millis() as u64,
                ttft_ms: None,
                input_tokens: 0,
                output_tokens: 0,
                stream,
                error_code: Some("UPSTREAM_UNAVAILABLE".to_string()),
            client: None,
            account: None,
            };
            record_request(&state, log);
            return protocol_error_response(
                protocol,
                502,
                "UPSTREAM_UNAVAILABLE",
                "No upstream provider succeeded.",
                &request_id,
            );
        }
        Err(ForwardError::Internal(message)) => {
            tracing::error!(%request_id, %message, "gateway internal error");
            let log = RequestLog {
                id: request_id.clone(),
                timestamp_ms: now_millis(),
                kind: "gateway".to_string(),
                method: "POST".to_string(),
                path: options.path.to_string(),
                model: Some(model.clone()),
                provider: None,
                status: 500,
                duration_ms: started.elapsed().as_millis() as u64,
                ttft_ms: None,
                input_tokens: 0,
                output_tokens: 0,
                stream,
                error_code: Some("INTERNAL_ERROR".to_string()),
            client: None,
            account: None,
            };
            record_request(&state, log);
            return protocol_error_response(
                protocol,
                500,
                "INTERNAL_ERROR",
                "Gateway request failed.",
                &request_id,
            );
        }
    };
    let resolved_model = state.runtime().config.resolve_model(&model);
    handle_success(
        state,
        request_id,
        protocol,
        options.path,
        model,
        resolved_model,
        stream,
        options.responses_api,
        masker,
        permit,
        started,
        success,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn handle_success(
    state: Arc<AppState>,
    request_id: String,
    inbound_protocol: Protocol,
    path: &str,
    requested_model: String,
    resolved_model: String,
    stream: bool,
    responses_api: bool,
    masker: Option<Masker>,
    permit: OwnedSemaphorePermit,
    started: Instant,
    success: ForwardSuccess,
) -> Response {
    if let Ok(mut map) = state.request_meta.lock() {
        if let Some(entry) = map.get_mut(&request_id) {
            entry.1 = success.account.clone();
        }
    }
    let ForwardSuccess {
        provider,
        target_protocol,
        status,
        content_type,
        body,
        idle_timeout_ms,
        ..
    } = success;
    if status >= 400 {
        let duration_ms = started.elapsed().as_millis() as u64;
        if target_protocol == inbound_protocol {
            let bytes = match body {
                ForwardBody::Buffered(bytes) => {
                    unmask_buffered_bytes(bytes, &content_type, masker.as_ref())
                }
                ForwardBody::Stream(_) => Bytes::new(),
            };
            let log = RequestLog {
                id: request_id,
                timestamp_ms: now_millis(),
                kind: "gateway".to_string(),
                method: "POST".to_string(),
                path: path.to_string(),
                model: Some(requested_model),
                provider: Some(provider),
                status,
                duration_ms,
                ttft_ms: None,
                input_tokens: 0,
                output_tokens: 0,
                stream,
                error_code: Some("UPSTREAM_REJECTED".to_string()),
            client: None,
            account: None,
            };
            record_request(&state, log);
            return raw_response(status, &content_type, bytes);
        }
        let log = RequestLog {
            id: request_id.clone(),
            timestamp_ms: now_millis(),
            kind: "gateway".to_string(),
            method: "POST".to_string(),
            path: path.to_string(),
            model: Some(requested_model),
            provider: Some(provider),
            status,
            duration_ms,
            ttft_ms: None,
            input_tokens: 0,
            output_tokens: 0,
            stream,
            error_code: Some("UPSTREAM_REJECTED".to_string()),
        client: None,
        account: None,
        };
        record_request(&state, log);
        return protocol_error_response(
            inbound_protocol,
            status,
            "UPSTREAM_REJECTED",
            "The upstream provider rejected the request.",
            &request_id,
        );
    }
    let duration_ms = started.elapsed().as_millis() as u64;
    if stream {
        if let ForwardBody::Stream(upstream) = body {
            return start_stream(
                state,
                request_id,
                inbound_protocol,
                target_protocol,
                responses_api,
                path.to_string(),
                requested_model,
                resolved_model,
                provider,
                status,
                content_type,
                idle_timeout_ms,
                masker,
                permit,
                started,
                upstream,
            );
        }
        if target_protocol != inbound_protocol {
            return protocol_error_response(
                inbound_protocol,
                502,
                "INVALID_UPSTREAM_RESPONSE",
                "Upstream returned a buffered response to a streaming request.",
                &request_id,
            );
        }
        let bytes = match body {
            ForwardBody::Buffered(bytes) => {
                unmask_buffered_bytes(bytes, &content_type, masker.as_ref())
            }
            ForwardBody::Stream(_) => Bytes::new(),
        };
        let log = RequestLog {
            id: request_id,
            timestamp_ms: now_millis(),
            kind: "gateway".to_string(),
            method: "POST".to_string(),
            path: path.to_string(),
            model: Some(requested_model),
            provider: Some(provider),
            status,
            duration_ms,
            ttft_ms: None,
            input_tokens: 0,
            output_tokens: 0,
            stream: true,
            error_code: None,
        client: None,
        account: None,
        };
        record_request(&state, log);
        return raw_response(status, &content_type, bytes);
    }
    if target_protocol != inbound_protocol {
        return convert_response(
            &state,
            request_id,
            inbound_protocol,
            target_protocol,
            path,
            requested_model,
            resolved_model,
            false,
            masker,
            started,
            provider,
            status,
            body,
        );
    }
    let bytes = match body {
        ForwardBody::Buffered(bytes) => bytes,
        ForwardBody::Stream(_) => {
            return protocol_error_response(
                inbound_protocol,
                502,
                "INVALID_UPSTREAM_RESPONSE",
                "Upstream returned a streaming response to a non-streaming request.",
                &request_id,
            );
        }
    };
    let lower_type = content_type.to_ascii_lowercase();
    let mut usage = TokenUsage::default();
    let output = if lower_type.contains("json")
        || bytes
            .first()
            .is_some_and(|byte| matches!(byte, b'{' | b'['))
    {
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(mut value) => {
                usage = if responses_api {
                    value
                        .get("usage")
                        .and_then(Value::as_object)
                        .map(|entry| TokenUsage {
                            input_tokens: entry
                                .get("input_tokens")
                                .and_then(Value::as_u64)
                                .unwrap_or_default(),
                            output_tokens: entry
                                .get("output_tokens")
                                .and_then(Value::as_u64)
                                .unwrap_or_default(),
                        })
                        .unwrap_or_default()
                } else {
                    protocol::extract_usage(inbound_protocol, &value).unwrap_or_default()
                };
                if let Some(masker) = masker.as_ref() {
                    masker.unmask_json(&mut value);
                    let serialized = serde_json::to_vec(&value).unwrap_or_else(|_| bytes.to_vec());
                    Bytes::from(serialized)
                } else {
                    bytes
                }
            }
            Err(_) => unmask_buffered_bytes(bytes, &content_type, masker.as_ref()),
        }
    } else {
        unmask_buffered_bytes(bytes, &content_type, masker.as_ref())
    };
    let log = RequestLog {
        id: request_id,
        timestamp_ms: now_millis(),
        kind: "gateway".to_string(),
        method: "POST".to_string(),
        path: path.to_string(),
        model: Some(requested_model),
        provider: Some(provider),
        status,
        duration_ms,
        ttft_ms: None,
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        stream: false,
        error_code: None,
    client: None,
    account: None,
    };
    record_request(&state, log);
    let output_type = content_type.as_str();
    raw_response(status, output_type, output)
}

#[allow(clippy::too_many_arguments)]
fn convert_response(
    state: &Arc<AppState>,
    request_id: String,
    inbound_protocol: Protocol,
    target_protocol: Protocol,
    path: &str,
    requested_model: String,
    resolved_model: String,
    stream: bool,
    masker: Option<Masker>,
    started: Instant,
    provider: String,
    status: u16,
    body: ForwardBody,
) -> Response {
    let duration_ms = started.elapsed().as_millis() as u64;
    let bytes = match body {
        ForwardBody::Buffered(bytes) => bytes,
        ForwardBody::Stream(_) => {
            return protocol_error_response(
                inbound_protocol,
                502,
                "INVALID_UPSTREAM_RESPONSE",
                "Unexpected streaming response for a buffered conversion.",
                &request_id,
            );
        }
    };
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => {
            let log = RequestLog {
                id: request_id.clone(),
                timestamp_ms: now_millis(),
                kind: "gateway".to_string(),
                method: "POST".to_string(),
                path: path.to_string(),
                model: Some(requested_model),
                provider: Some(provider),
                status: 502,
                duration_ms,
                ttft_ms: None,
                input_tokens: 0,
                output_tokens: 0,
                stream,
                error_code: Some("INVALID_UPSTREAM_RESPONSE".to_string()),
            client: None,
            account: None,
            };
            record_request(state, log);
            return protocol_error_response(
                inbound_protocol,
                502,
                "INVALID_UPSTREAM_RESPONSE",
                "Upstream returned an invalid JSON response.",
                &request_id,
            );
        }
    };
    let canonical = match protocol::parse_response(target_protocol, &value) {
        Ok(canonical) => canonical,
        Err(error) => {
            let log = RequestLog {
                id: request_id.clone(),
                timestamp_ms: now_millis(),
                kind: "gateway".to_string(),
                method: "POST".to_string(),
                path: path.to_string(),
                model: Some(requested_model),
                provider: Some(provider),
                status: 502,
                duration_ms,
                ttft_ms: None,
                input_tokens: 0,
                output_tokens: 0,
                stream,
                error_code: Some(error.code.to_string()),
            client: None,
            account: None,
            };
            record_request(state, log);
            return protocol_error_response(
                inbound_protocol,
                502,
                "INVALID_UPSTREAM_RESPONSE",
                &error.message,
                &request_id,
            );
        }
    };
    let mut encoded = match protocol::encode_response(inbound_protocol, &canonical, &resolved_model)
    {
        Ok(value) => value,
        Err(error) => {
            let log = RequestLog {
                id: request_id.clone(),
                timestamp_ms: now_millis(),
                kind: "gateway".to_string(),
                method: "POST".to_string(),
                path: path.to_string(),
                model: Some(requested_model),
                provider: Some(provider),
                status: 502,
                duration_ms,
                ttft_ms: None,
                input_tokens: 0,
                output_tokens: 0,
                stream,
                error_code: Some(error.code.to_string()),
            client: None,
            account: None,
            };
            record_request(state, log);
            return protocol_error_response(
                inbound_protocol,
                502,
                "RESPONSE_CONVERSION_FAILED",
                &error.message,
                &request_id,
            );
        }
    };
    if let Some(masker) = masker.as_ref() {
        masker.unmask_json(&mut encoded);
    }
    let serialized = serde_json::to_vec(&encoded).unwrap_or_else(|_| b"{}".to_vec());
    let log = RequestLog {
        id: request_id,
        timestamp_ms: now_millis(),
        kind: "gateway".to_string(),
        method: "POST".to_string(),
        path: path.to_string(),
        model: Some(requested_model),
        provider: Some(provider),
        status,
        duration_ms,
        ttft_ms: None,
        input_tokens: canonical.usage.input_tokens,
        output_tokens: canonical.usage.output_tokens,
        stream,
        error_code: None,
    client: None,
    account: None,
    };
    record_request(state, log);
    raw_response(
        status,
        "application/json; charset=utf-8",
        Bytes::from(serialized),
    )
}

fn unmask_buffered_bytes(bytes: Bytes, content_type: &str, masker: Option<&Masker>) -> Bytes {
    let Some(masker) = masker else {
        return bytes;
    };
    if content_type.to_ascii_lowercase().contains("json") {
        if let Ok(mut value) = serde_json::from_slice::<Value>(&bytes) {
            masker.unmask_json(&mut value);
            if let Ok(serialized) = serde_json::to_vec(&value) {
                return Bytes::from(serialized);
            }
        }
    }
    if content_type.to_ascii_lowercase().starts_with("text/") {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            return Bytes::from(masker.unmask_text(text));
        }
    }
    bytes
}

#[allow(clippy::too_many_arguments)]
fn start_stream(
    state: Arc<AppState>,
    request_id: String,
    protocol: Protocol,
    target_protocol: Protocol,
    responses_api: bool,
    path: String,
    requested_model: String,
    resolved_model: String,
    provider: String,
    status: u16,
    content_type: String,
    idle_timeout_ms: u64,
    masker: Option<Masker>,
    permit: OwnedSemaphorePermit,
    started: Instant,
    mut upstream: crate::forward::ByteStream,
) -> Response {
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(16);
    let response_request_id = request_id.clone();
    let max_response_bytes = state.runtime().config.limits.max_response_bytes;
    let max_event_bytes = MAX_SSE_EVENT_BYTES.min(max_response_bytes.max(1));
    tokio::spawn(async move {
        let _permit = permit;
        let mut unmasker = masker.map(StreamUnmasker::new);
        let mut converter = if target_protocol != protocol {
            Some(crate::forward::convert::StreamConverter::new(
                target_protocol,
                protocol,
                resolved_model,
            ))
        } else {
            None
        };
        let mut buffer = SseBuffer::new(max_event_bytes);
        let mut usage = TokenUsage::default();
        let mut terminal_seen = false;
        let mut cancelled = false;
        let mut ttft_ms: Option<u64> = None;
        let mut error_code: Option<String> = None;
        let mut error_message = "";
        let mut received_bytes = 0usize;
        let mut sent_bytes = 0usize;
        let idle = Duration::from_millis(idle_timeout_ms.max(1));
        loop {
            let next = tokio::select! {
                _ = tx.closed() => {
                    cancelled = true;
                    break;
                }
                result = tokio::time::timeout(idle, upstream.next()) => result,
            };
            match next {
                Err(_) => {
                    if !terminal_seen {
                        error_code = Some("STREAM_IDLE_TIMEOUT".to_string());
                        error_message = "Upstream stream timed out.";
                    }
                    break;
                }
                Ok(None) => {
                    if !terminal_seen {
                        error_code = Some("STREAM_INTERRUPTED".to_string());
                        error_message = "Upstream stream ended before a terminal event.";
                    }
                    break;
                }
                Ok(Some(Err(_))) => {
                    if !terminal_seen {
                        error_code = Some("STREAM_INTERRUPTED".to_string());
                        error_message = "Upstream stream was interrupted.";
                    }
                    break;
                }
                Ok(Some(Ok(chunk))) => {
                    received_bytes = received_bytes.saturating_add(chunk.len());
                    if received_bytes > max_response_bytes {
                        error_code = Some("RESPONSE_TOO_LARGE".to_string());
                        error_message = "Upstream response exceeded the configured size limit.";
                        break;
                    }
                    let events = match buffer.push(&chunk) {
                        Ok(events) => events,
                        Err(_) => {
                            error_code = Some("RESPONSE_TOO_LARGE".to_string());
                            error_message =
                                "Upstream SSE event exceeded the configured size limit.";
                            break;
                        }
                    };
                    for event in events {
                        let processed = process_stream_event(
                            &event,
                            protocol,
                            responses_api,
                            converter.as_mut(),
                            &mut unmasker,
                            &mut usage,
                        );
                        if processed.terminal {
                            terminal_seen = true;
                        }
                        if processed.bytes.is_empty() {
                            continue;
                        }
                        sent_bytes = sent_bytes.saturating_add(processed.bytes.len());
                        if sent_bytes > max_response_bytes {
                            error_code = Some("RESPONSE_TOO_LARGE".to_string());
                            error_message = "Upstream response exceeded the configured size limit.";
                            break;
                        }
                        if ttft_ms.is_none() {
                            ttft_ms = Some(started.elapsed().as_millis() as u64);
                        }
                        if tx.send(Ok(Bytes::from(processed.bytes))).await.is_err() {
                            cancelled = true;
                            break;
                        }
                    }
                    if cancelled || error_code.is_some() {
                        break;
                    }
                }
            }
        }
        if !cancelled {
            let trailing = buffer.finish();
            if !trailing.is_empty() {
                let processed = process_stream_event(
                    &trailing,
                    protocol,
                    responses_api,
                    converter.as_mut(),
                    &mut unmasker,
                    &mut usage,
                );
                if processed.terminal {
                    terminal_seen = true;
                }
                if sent_bytes.saturating_add(processed.bytes.len()) > max_response_bytes {
                    if error_code.is_none() {
                        error_code = Some("RESPONSE_TOO_LARGE".to_string());
                        error_message = "Upstream response exceeded the configured size limit.";
                    }
                } else if !processed.bytes.is_empty() {
                    if ttft_ms.is_none() {
                        ttft_ms = Some(started.elapsed().as_millis() as u64);
                    }
                    if tx.send(Ok(Bytes::from(processed.bytes))).await.is_err() {
                        cancelled = true;
                    }
                }
            }
            if !cancelled && terminal_seen && error_code.is_none() {
                if let Some(converter) = converter.as_mut() {
                    let bytes = converter.finish_if_needed(&usage);
                    if !bytes.is_empty() {
                        if sent_bytes.saturating_add(bytes.len()) > max_response_bytes {
                            error_code = Some("RESPONSE_TOO_LARGE".to_string());
                            error_message = "Upstream response exceeded the configured size limit.";
                        } else {
                            if ttft_ms.is_none() {
                                ttft_ms = Some(started.elapsed().as_millis() as u64);
                            }
                            if tx.send(Ok(Bytes::from(bytes))).await.is_err() {
                                cancelled = true;
                            }
                        }
                    }
                }
            }
            if !cancelled && !terminal_seen && error_code.is_none() {
                error_code = Some("STREAM_INTERRUPTED".to_string());
                error_message = "Upstream stream ended before a terminal event.";
            }
            if !cancelled {
                if let Some(code) = error_code.clone() {
                    let event = sse::error_event(protocol, &code, error_message);
                    let _ = tx.send(Ok(Bytes::from(event))).await;
                }
            }
        }
        drop(tx);
        let duration_ms = started.elapsed().as_millis() as u64;
        if cancelled {
            if let Ok(mut ledger) = state.ledger.lock() {
                ledger.record_cancelled();
            }
            error_code = Some("CLIENT_CANCELLED".to_string());
        }
        let log = RequestLog {
            id: request_id,
            timestamp_ms: now_millis(),
            kind: "gateway".to_string(),
            method: "POST".to_string(),
            path,
            model: Some(requested_model),
            provider: Some(provider),
            status,
            duration_ms,
            ttft_ms,
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            stream: true,
            error_code,
            client: None,
            account: None,
        };
        record_request(&state, log);
    });
    let stream = ReceiverStream::new(rx);
    let mut response = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::OK))
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-cache")
        .header("x-accel-buffering", "no")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    if let Ok(value) = header::HeaderValue::from_str(&response_request_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}

fn process_stream_event(
    event: &[u8],
    protocol: Protocol,
    responses_api: bool,
    converter: Option<&mut crate::forward::convert::StreamConverter>,
    unmasker: &mut Option<StreamUnmasker>,
    usage: &mut TokenUsage,
) -> sse::ProcessedEvent {
    if responses_api {
        return sse::process_responses_event(event, unmasker.as_mut(), usage);
    }
    match converter {
        Some(converter) => {
            let converted = converter.handle_event(event, unmasker.as_mut(), usage);
            sse::ProcessedEvent {
                bytes: converted.bytes,
                terminal: converted.terminal,
            }
        }
        None => sse::process_event(event, protocol, unmasker.as_mut(), usage),
    }
}

fn raw_response(status: u16, content_type: &str, bytes: Bytes) -> Response {
    let content_type = if content_type.trim().is_empty() {
        "application/json; charset=utf-8"
    } else {
        content_type
    };
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY))
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn json_response(status: u16, payload: Value) -> Response {
    let bytes = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::OK))
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn record_request(state: &AppState, log: RequestLog) {
    let max_logs = state.runtime().config.limits.max_logs;
    let (client, account) = state
        .request_meta
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&log.id))
        .unwrap_or((None, None));
    if let Ok(mut ledger) = state.ledger.lock() {
        ledger.record_request_with_meta(log, client, account, max_logs);
    }
    state.mark_dirty();
}

#[allow(dead_code)]
fn _assert_stream_send() {
    let _ = ReceiverStream::<Result<Bytes, std::io::Error>>::new(mpsc::channel(1).1);
    let _ = std::marker::PhantomData::<Infallible>;
}
