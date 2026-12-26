pub mod convert;
pub mod sse;

use crate::config::{
    APP_VERSION, AuthConfig, Config, ENV_CA_FILE, ENV_PROXY, Protocol, UpstreamConfig,
    auth_has_secret, resolve_auth_secret,
};
use crate::core::protocol::{self, CanonicalRequest, ParseOptions, ProtocolError};
use crate::core::routing::RuntimeRouter;
use bytes::Bytes;
use futures_util::Stream;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::redirect::Policy;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>;

#[derive(Debug, Clone)]
pub struct AttemptRecord {
    pub provider: String,
    pub outcome: String,
}

pub struct ForwardInput<'a> {
    pub inbound_protocol: Protocol,
    pub masked_body: &'a Value,
    pub stream: bool,
    pub model_hint: &'a str,
    pub responses_api: bool,
    pub session_key: Option<&'a str>,
    pub subscription_manager: Option<Arc<crate::core::subscription::SubscriptionManager>>,
}

pub struct ForwardSuccess {
    pub provider: String,
    pub target_protocol: Protocol,
    pub status: u16,
    pub content_type: String,
    pub body: ForwardBody,
    pub attempts: Vec<AttemptRecord>,
    pub idle_timeout_ms: u64,
    pub account: Option<String>,
}

pub enum ForwardBody {
    Buffered(Bytes),
    Stream(ByteStream),
}

pub enum ForwardError {
    Protocol(ProtocolError),
    UpstreamUnavailable { attempts: Vec<AttemptRecord> },
    Internal(String),
}

impl ForwardError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Protocol(error) => error.code,
            Self::UpstreamUnavailable { .. } => "UPSTREAM_UNAVAILABLE",
            Self::Internal(_) => "INTERNAL_ERROR",
        }
    }

    pub fn attempts(&self) -> &[AttemptRecord] {
        match self {
            Self::UpstreamUnavailable { attempts } => attempts,
            _ => &[],
        }
    }
}

pub struct UpstreamTransport {
    client: reqwest::Client,
    max_response_bytes: usize,
}

impl UpstreamTransport {
    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn build(config: &Config) -> Result<Self, String> {
        let mut builder = reqwest::Client::builder()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_millis(config.network.connect_timeout_ms))
            .pool_max_idle_per_host(config.network.pool_idle_per_host)
            .pool_idle_timeout(Duration::from_secs(90))
            .user_agent(format!("baton/{}", APP_VERSION));

        let ca_path = std::env::var(ENV_CA_FILE)
            .ok()
            .filter(|entry| !entry.trim().is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| config.network.custom_ca_file.clone());
        if let Some(path) = ca_path {
            for certificate in load_ca_certificates(&path)? {
                builder = builder.add_root_certificate(certificate);
            }
        }

        let proxy_url = std::env::var(ENV_PROXY)
            .ok()
            .filter(|entry| !entry.trim().is_empty())
            .or_else(|| config.network.proxy.clone());
        if let Some(proxy) = proxy_url {
            builder = builder.proxy(build_proxy(&proxy)?);
        } else {
            builder = builder.no_proxy();
        }

        let client = builder.build().map_err(|error| error.to_string())?;
        Ok(Self {
            client,
            max_response_bytes: config.limits.max_response_bytes,
        })
    }

    pub async fn execute(
        &self,
        config: &Config,
        router: &RuntimeRouter,
        input: ForwardInput<'_>,
    ) -> Result<ForwardSuccess, ForwardError> {
        let candidates = match router.ordered_candidates(config, input.model_hint, input.session_key) {
            Ok(candidates) => candidates,
            Err(crate::core::routing::RouteError::MissingEntitlement(capability)) => {
                return Err(ForwardError::Internal(format!(
                    "missing entitlement: {capability}"
                )));
            }
            Err(crate::core::routing::RouteError::NoAvailableProvider) => {
                return Err(ForwardError::UpstreamUnavailable {
                    attempts: Vec::new(),
                });
            }
        };
        let max_attempts = config.routing.max_attempts.max(1);
        let mut attempts = Vec::new();
        let mut sends = 0usize;
        let mut stop_retrying = false;
        let mut refreshed_upstreams = std::collections::HashSet::new();
        let mut protocol_error: Option<ProtocolError> = None;
        let mut canonical_cache: Option<Result<CanonicalRequest, ProtocolError>> = None;

        for _round in 0..max_attempts {
            if stop_retrying {
                break;
            }
            let mut sent_this_round = false;
            for candidate in &candidates {
                if sends >= max_attempts {
                    break;
                }
                let Some(base_url) = candidate.upstream.base_url.as_deref() else {
                    attempts.push(AttemptRecord {
                        provider: candidate.upstream.id.clone(),
                        outcome: "unconfigured".to_string(),
                    });
                    continue;
                };
                let preferred_account = if config.routing.session_affinity {
                    input
                        .session_key
                        .and_then(|key| router.affinity_for(key))
                        .and_then(|(upstream_id, account_id)| {
                            (upstream_id == candidate.upstream.id).then_some(account_id)
                        })
                } else {
                    None
                };
                let Some(account) = router.select_account_for(&candidate.upstream, preferred_account.as_deref()) else {
                    attempts.push(AttemptRecord {
                        provider: candidate.upstream.id.clone(),
                        outcome: "no-account".to_string(),
                    });
                    continue;
                };
                if !router.try_acquire_rate_limit(&candidate.upstream, std::time::Instant::now()) {
                    attempts.push(AttemptRecord {
                        provider: candidate.upstream.id.clone(),
                        outcome: "rate-limited".to_string(),
                    });
                    continue;
                }
                let outbound_model = candidate.outbound_model();
                let target_protocol = candidate.upstream.protocol;
                let (payload, target_path) = if input.responses_api {
                    if target_protocol != Protocol::Openai {
                        protocol_error = Some(protocol::ProtocolError::invalid(
                            "Responses API requires an OpenAI-compatible upstream",
                        ));
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome: "unsupported-request".to_string(),
                        });
                        continue;
                    }
                    let mut body = input.masked_body.clone();
                    if let Some(object) = body.as_object_mut() {
                        object.insert("model".to_string(), Value::String(outbound_model.clone()));
                    }
                    (body, "/responses".to_string())
                } else if target_protocol == input.inbound_protocol {
                    let mut body = input.masked_body.clone();
                    if target_protocol != Protocol::Gemini {
                        if let Some(object) = body.as_object_mut() {
                            object
                                .insert("model".to_string(), Value::String(outbound_model.clone()));
                        }
                    }
                    (
                        body,
                        protocol::upstream_path(target_protocol, input.stream, &outbound_model),
                    )
                } else {
                    let canonical = canonical_cache.get_or_insert_with(|| {
                        protocol::parse_request(
                            input.inbound_protocol,
                            input.masked_body,
                            ParseOptions {
                                model_hint: Some(&candidate.resolved_model),
                                stream_hint: Some(input.stream),
                            },
                        )
                    });
                    let canonical = match canonical {
                        Ok(value) => value,
                        Err(error) => {
                            protocol_error = Some(error.clone());
                            attempts.push(AttemptRecord {
                                provider: candidate.upstream.id.clone(),
                                outcome: "unsupported-request".to_string(),
                            });
                            continue;
                        }
                    };
                    match protocol::encode_request(target_protocol, canonical, &outbound_model) {
                        Ok(payload) => (
                            payload,
                            protocol::upstream_path(target_protocol, input.stream, &outbound_model),
                        ),
                        Err(error) => {
                            protocol_error = Some(error);
                            attempts.push(AttemptRecord {
                                provider: candidate.upstream.id.clone(),
                                outcome: "unsupported-request".to_string(),
                            });
                            continue;
                        }
                    }
                };
                let headers = match build_request_headers(
                    config,
                    &candidate.upstream,
                    &account.auth,
                    &account.id,
                    input.stream,
                ) {
                    Ok(headers) => headers,
                    Err(outcome) => {
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome,
                        });
                        continue;
                    }
                };
                let url = format!("{base_url}{target_path}");
                let body_bytes = match serde_json::to_vec(&payload) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        return Err(ForwardError::Internal(
                            "failed to serialize upstream request".to_string(),
                        ));
                    }
                };
                let timeout = Duration::from_millis(candidate.upstream.timeout_ms);
                sends += 1;
                sent_this_round = true;
                router.record_attempt(&candidate.upstream.id);
                let request = self.client.post(&url).headers(headers).body(body_bytes.clone());
                let send_result = tokio::time::timeout(timeout, request.send()).await;
                let mut response = match send_result {
                    Err(_) => {
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome: "timeout".to_string(),
                        });
                        router.record_failure(
                            &candidate.upstream.id,
                            config.routing.failure_threshold,
                            config.routing.cooldown_ms,
                            std::time::Instant::now(),
                        );
                        stop_retrying = true;
                        break;
                    }
                    Ok(Err(error)) => {
                        let outcome = if error.is_timeout() {
                            "timeout"
                        } else if error.is_connect() {
                            "connect-error"
                        } else {
                            "network-error"
                        };
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome: outcome.to_string(),
                        });
                        router.record_failure(
                            &candidate.upstream.id,
                            config.routing.failure_threshold,
                            config.routing.cooldown_ms,
                            std::time::Instant::now(),
                        );
                        if error.is_timeout() {
                            stop_retrying = true;
                            break;
                        }
                        continue;
                    }
                    Ok(Ok(response)) => response,
                };
                let mut status = response.status().as_u16();
                let membership_account = config
                    .subscriptions
                    .iter()
                    .find(|account| account.enabled && account.upstream_id == candidate.upstream.id)
                    .map(|account| account.id.clone());
                if status == 401
                    && membership_account.is_some()
                    && !refreshed_upstreams.contains(&candidate.upstream.id)
                {
                    if let (Some(manager), Some(account_id)) =
                        (&input.subscription_manager, membership_account)
                    {
                        refreshed_upstreams.insert(candidate.upstream.id.clone());
                        if manager
                            .refresh(&account_id, &config.data_dir(), &self.client)
                            .await
                            .is_ok()
                        {
                            if let Ok(refreshed_headers) = build_request_headers(
                                config,
                                &candidate.upstream,
                                &account.auth,
                                &account.id,
                                input.stream,
                            ) {
                                if let Ok(retry) = tokio::time::timeout(
                                    timeout,
                                    self.client.post(&url).headers(refreshed_headers).body(body_bytes.clone()).send(),
                                )
                                .await
                                {
                                    if let Ok(retry_response) = retry {
                                        status = retry_response.status().as_u16();
                                        response = retry_response;
                                    }
                                }
                            }
                        }
                    }
                }
                let content_type = response
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or(if input.stream {
                        "text/event-stream"
                    } else {
                        "application/json"
                    })
                    .to_string();
                let retryable_status =
                    matches!(status, 401 | 402 | 403 | 404 | 408 | 429) || status >= 500;
                if retryable_status || (300..400).contains(&status) {
                    attempts.push(AttemptRecord {
                        provider: candidate.upstream.id.clone(),
                        outcome: format!("status-{status}"),
                    });
                    drop(response);
                    router.record_failure(
                        &candidate.upstream.id,
                        config.routing.failure_threshold,
                        config.routing.cooldown_ms,
                        std::time::Instant::now(),
                    );
                    continue;
                }
                if status >= 400 {
                    match tokio::time::timeout(timeout, response.bytes()).await {
                        Ok(Ok(bytes)) if bytes.len() <= self.max_response_bytes => {
                            router.bind_session_affinity(config, input.session_key, &candidate.upstream.id, &account.id);
                            router.record_success(&candidate.upstream.id);
                            return Ok(ForwardSuccess {
                                provider: candidate.upstream.id.clone(),
                                target_protocol,
                                status,
                                content_type,
                                body: ForwardBody::Buffered(bytes),
                                attempts,
                                idle_timeout_ms: candidate.upstream.timeout_ms,
                account: Some(account.id.clone()),
                            });
                        }
                        Ok(Ok(_)) => {
                            attempts.push(AttemptRecord {
                                provider: candidate.upstream.id.clone(),
                                outcome: "response-too-large".to_string(),
                            });
                            router.record_failure(
                                &candidate.upstream.id,
                                config.routing.failure_threshold,
                                config.routing.cooldown_ms,
                                std::time::Instant::now(),
                            );
                            continue;
                        }
                        _ => {
                            attempts.push(AttemptRecord {
                                provider: candidate.upstream.id.clone(),
                                outcome: "network-error".to_string(),
                            });
                            router.record_failure(
                                &candidate.upstream.id,
                                config.routing.failure_threshold,
                                config.routing.cooldown_ms,
                                std::time::Instant::now(),
                            );
                            continue;
                        }
                    }
                }
                if input.stream {
                    if !content_type
                        .to_ascii_lowercase()
                        .contains("text/event-stream")
                    {
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome: "invalid-stream-content-type".to_string(),
                        });
                        drop(response);
                        router.record_failure(
                            &candidate.upstream.id,
                            config.routing.failure_threshold,
                            config.routing.cooldown_ms,
                            std::time::Instant::now(),
                        );
                        continue;
                    }
                    router.bind_session_affinity(config, input.session_key, &candidate.upstream.id, &account.id);
                    router.record_success(&candidate.upstream.id);
                    return Ok(ForwardSuccess {
                        provider: candidate.upstream.id.clone(),
                        target_protocol,
                        status,
                        content_type,
                        body: ForwardBody::Stream(Box::pin(response.bytes_stream())),
                        attempts,
                        idle_timeout_ms: candidate.upstream.timeout_ms,
                account: Some(account.id.clone()),
                    });
                }
                match tokio::time::timeout(timeout, response.bytes()).await {
                    Ok(Ok(bytes)) if bytes.len() <= self.max_response_bytes => {
                        router.bind_session_affinity(config, input.session_key, &candidate.upstream.id, &account.id);
                        router.record_success(&candidate.upstream.id);
                        return Ok(ForwardSuccess {
                            provider: candidate.upstream.id.clone(),
                            target_protocol,
                            status,
                            content_type,
                            body: ForwardBody::Buffered(bytes),
                            attempts,
                            idle_timeout_ms: candidate.upstream.timeout_ms,
                account: Some(account.id.clone()),
                        });
                    }
                    Ok(Ok(_)) => {
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome: "response-too-large".to_string(),
                        });
                        router.record_failure(
                            &candidate.upstream.id,
                            config.routing.failure_threshold,
                            config.routing.cooldown_ms,
                            std::time::Instant::now(),
                        );
                    }
                    Ok(Err(error)) => {
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome: if error.is_timeout() {
                                "timeout".to_string()
                            } else {
                                "network-error".to_string()
                            },
                        });
                        router.record_failure(
                            &candidate.upstream.id,
                            config.routing.failure_threshold,
                            config.routing.cooldown_ms,
                            std::time::Instant::now(),
                        );
                    }
                    Err(_) => {
                        attempts.push(AttemptRecord {
                            provider: candidate.upstream.id.clone(),
                            outcome: "timeout".to_string(),
                        });
                        router.record_failure(
                            &candidate.upstream.id,
                            config.routing.failure_threshold,
                            config.routing.cooldown_ms,
                            std::time::Instant::now(),
                        );
                    }
                }
            }
            if !sent_this_round {
                break;
            }
        }
        if let Some(error) = protocol_error {
            return Err(ForwardError::Protocol(error));
        }
        Err(ForwardError::UpstreamUnavailable { attempts })
    }
}

fn build_request_headers(
    config: &Config,
    upstream: &UpstreamConfig,
    account_auth: &AuthConfig,
    _account_id: &str,
    stream: bool,
) -> Result<HeaderMap, String> {
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for (name, value) in &upstream.headers {
        headers.insert(name.to_ascii_lowercase(), value.clone());
    }
    headers.insert("content-type".to_string(), "application/json".to_string());
    headers.insert(
        "accept".to_string(),
        if stream {
            "text/event-stream".to_string()
        } else {
            "application/json".to_string()
        },
    );
    let auth_config = if auth_has_secret(account_auth) {
        account_auth
    } else {
        &upstream.auth
    };
    let configured_auth = auth_has_secret(auth_config);
    let api_key = if configured_auth {
        let key = resolve_auth_secret(auth_config).map_err(|_| "auth-unavailable".to_string())?;
        Some(key.ok_or_else(|| "auth-unavailable".to_string())?)
    } else {
        None
    };
    if let Some(key) = api_key {
        match upstream.protocol {
            Protocol::Openai => {
                headers.insert("authorization".to_string(), format!("Bearer {key}"));
            }
            Protocol::Anthropic => {
                headers.insert("x-api-key".to_string(), key);
                headers.insert("anthropic-version".to_string(), "2023-06-01".to_string());
            }
            Protocol::Gemini => {
                headers.insert("x-goog-api-key".to_string(), key);
            }
        }
    }
    for (name, value) in &upstream.legacy_headers {
        headers.insert(name.to_ascii_lowercase(), value.clone());
    }
    if headers.contains_key("authorization") || headers.contains_key("x-api-key") {
        if upstream.protocol == Protocol::Anthropic && !headers.contains_key("anthropic-version") {
            headers.insert("anthropic-version".to_string(), "2023-06-01".to_string());
        }
    }
    let _ = config;
    let mut result = HeaderMap::new();
    for (name, value) in headers {
        let header_name =
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| "invalid-header".to_string())?;
        let header_value =
            HeaderValue::from_str(&value).map_err(|_| "invalid-header".to_string())?;
        result.insert(header_name, header_value);
    }
    Ok(result)
}

fn load_ca_certificates(path: &std::path::Path) -> Result<Vec<reqwest::Certificate>, String> {
    let raw = fs::read_to_string(path).map_err(|_| "unable to read CA file".to_string())?;
    let begin = "-----BEGIN CERTIFICATE-----";
    let end = "-----END CERTIFICATE-----";
    let mut certificates = Vec::new();
    let mut remaining = raw.as_str();
    while let Some(start) = remaining.find(begin) {
        let Some(finish) = remaining[start..].find(end) else {
            return Err("invalid CA certificate block".to_string());
        };
        let block_end = start + finish + end.len();
        let block = &remaining[start..block_end];
        let certificate = reqwest::Certificate::from_pem(block.as_bytes())
            .map_err(|_| "invalid CA certificate".to_string())?;
        certificates.push(certificate);
        remaining = &remaining[block_end..];
    }
    if certificates.is_empty() {
        return Err("CA file contains no certificates".to_string());
    }
    Ok(certificates)
}

fn build_proxy(raw: &str) -> Result<reqwest::Proxy, String> {
    let mut url = url::Url::parse(raw.trim()).map_err(|_| "invalid proxy url".to_string())?;
    let username = url.username().to_string();
    let password = url.password().map(ToString::to_string);
    url.set_username("")
        .map_err(|_| "invalid proxy url".to_string())?;
    url.set_password(None)
        .map_err(|_| "invalid proxy url".to_string())?;
    let proxy = reqwest::Proxy::all(url.as_str()).map_err(|_| "invalid proxy url".to_string())?;
    if !username.is_empty() || password.is_some() {
        Ok(proxy.basic_auth(&username, password.as_deref().unwrap_or("")))
    } else {
        Ok(proxy)
    }
}
