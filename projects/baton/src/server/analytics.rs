use crate::app::{AppState, RequestId, is_loopback_host};
use crate::config::{Config, auth_has_secret};
use crate::server::providers::test_upstream;
use axum::extract::{Extension, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

fn cutoff_for(period: &str, now: u64) -> u64 {
    let day_ms = 86_400_000u64;
    match period {
        "7d" => now.saturating_sub(7 * day_ms),
        "30d" => now.saturating_sub(30 * day_ms),
        _ => now.saturating_sub(now % day_ms),
    }
}

pub async fn usage_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let period = match params.get("period").map(String::as_str) {
        Some("7d") => "7d",
        Some("30d") => "30d",
        _ => "today",
    };
    let group = match params.get("group").map(String::as_str) {
        Some("account") => "account",
        Some("model") => "model",
        Some("client") => "client",
        _ => "provider",
    };
    let now = now_millis();
    let cutoff = cutoff_for(period, now);
    let logs = state
        .ledger
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .logs
        .iter()
        .filter(|log| log.timestamp_ms >= cutoff)
        .cloned()
        .collect::<Vec<_>>();

    let mut requests = 0u64;
    let mut successes = 0u64;
    let mut errors = 0u64;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut duration_ms = 0u64;
    let mut ttft_sum = 0u64;
    let mut ttft_count = 0u64;
    let mut series: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let mut groups: BTreeMap<String, (u64, u64, u64, u64, u64, u64)> = BTreeMap::new();

    for log in &logs {
        requests += 1;
        let ok = log.status >= 200 && log.status < 400 && log.error_code.is_none();
        if ok {
            successes += 1;
        } else {
            errors += 1;
        }
        input_tokens += log.input_tokens;
        output_tokens += log.output_tokens;
        duration_ms += log.duration_ms;
        if let Some(ttft) = log.ttft_ms {
            ttft_sum += ttft;
            ttft_count += 1;
        }
        let bucket = bucket_for(log.timestamp_ms, period);
        let entry = series.entry(bucket).or_insert((0, 0, 0));
        entry.0 += 1;
        entry.1 += log.input_tokens + log.output_tokens;
        if ok {
            entry.2 += 1;
        }
        let key = match group {
            "account" => log.account.clone().unwrap_or_else(|| "default".to_string()),
            "model" => log.model.clone().unwrap_or_else(|| "unknown".to_string()),
            "client" => log.client.clone().unwrap_or_else(|| "unknown".to_string()),
            _ => log.provider.clone().unwrap_or_else(|| "unknown".to_string()),
        };
        let agg = groups.entry(key).or_insert((0, 0, 0, 0, 0, 0));
        agg.0 += 1;
        if ok {
            agg.1 += 1;
        } else {
            agg.2 += 1;
        }
        agg.3 += log.input_tokens;
        agg.4 += log.output_tokens;
        agg.5 += log.duration_ms;
    }
    let series = series
        .into_iter()
        .map(|(bucket, (requests, tokens, successes))| {
            json!({"bucket": bucket, "requests": requests, "tokens": tokens, "successes": successes})
        })
        .collect::<Vec<_>>();
    let groups = groups
        .into_iter()
        .map(|(key, (requests, successes, errors, input_tokens, output_tokens, duration))| {
            json!({
                "key": key,
                "requests": requests,
                "successes": successes,
                "errors": errors,
                "input_tokens": input_tokens,
                "output_tokens": output_tokens,
                "avg_latency_ms": if requests > 0 { duration / requests } else { 0 },
            })
        })
        .collect::<Vec<_>>();
    axum::Json(json!({
        "period": period,
        "group": group,
        "estimated": false,
        "totals": {
            "requests": requests,
            "successes": successes,
            "errors": errors,
            "success_rate": if requests > 0 { (successes as f64 / requests as f64) * 100.0 } else { 0.0 },
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "avg_latency_ms": if requests > 0 { duration_ms / requests } else { 0 },
            "avg_ttft_ms": if ttft_count > 0 { ttft_sum / ttft_count } else { 0 },
        },
        "series": series,
        "groups": groups,
    }))
    .into_response()
}

fn bucket_for(timestamp_ms: u64, period: &str) -> String {
    let day_ms = 86_400_000u64;
    let day_index = timestamp_ms / day_ms;
    let seconds = timestamp_ms / 1000;
    let day = (seconds / 86_400) as i64;
    let (year, month, day_of_month) = civil_from_days(day);
    if period == "today" {
        format!("{:02}:00", (seconds % 86_400) / 3600)
    } else {
        let _ = day_index;
        format!("{year:04}-{month:02}-{day_of_month:02}")
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

pub async fn diagnostics_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let runtime = state.runtime();
    let saved = state.config_path.as_ref().and_then(|path| {
        if path.exists() {
            Config::load_from_path(path).ok()
        } else {
            None
        }
    });
    let config_valid = match &saved {
        Some(config) => config.validate().is_ok() && config == &runtime.config,
        None => true,
    };
    let missing_credentials = runtime
        .config
        .upstreams
        .iter()
        .filter(|upstream| upstream.enabled && !auth_has_secret(&upstream.auth) && upstream.accounts.is_empty())
        .map(|upstream| upstream.id.clone())
        .collect::<Vec<_>>();
    let targets = runtime
        .config
        .upstreams
        .iter()
        .filter(|item| item.enabled && item.base_url.is_some())
        .take(8)
        .cloned()
        .collect::<Vec<_>>();
    let checked = targets.len();
    let probe_state = state.clone();
    let probes = targets.into_iter().map(|upstream| {
        let probe_state = probe_state.clone();
        async move {
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(4),
                test_upstream(&probe_state, &upstream, &json!({})),
            )
            .await;
            let value = match result {
                Ok(response) => {
                    let (_, body) = response.into_parts();
                    let bytes = axum::body::to_bytes(body, probe_state.max_request_bytes())
                        .await
                        .unwrap_or_default();
                    serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| json!({}))
                }
                Err(_) => json!({"code": "TIMEOUT", "message": "diagnostics probe timed out"}),
            };
            (upstream.id, value)
        }
    });
    let results = futures_util::future::join_all(probes).await;
    let reachable = results
        .iter()
        .filter(|(_, value)| value["status"] == "ok")
        .count();
    let unreachable = results
        .into_iter()
        .filter(|(_, value)| value["status"] != "ok")
        .map(|(provider, value)| {
            json!({"provider": provider, "code": value["code"], "message": value["message"]})
        })
        .collect::<Vec<_>>();
    let models = runtime
        .config
        .all_models()
        .into_iter()
        .filter(|model| model != "*")
        .collect::<Vec<_>>();
    let gateway_key = state.gateway_keys.first().is_some();
    let checks = vec![
        check(
            "gateway_running",
            "ok",
            "Gateway is running and serving diagnostics.",
            None,
        ),
        check(
            "port",
            "ok",
            &format!("Listening on {}:{}", state.listen_host, state.listen_port),
            if is_loopback_host(&state.listen_host) {
                None
            } else {
                Some("DIAG_NON_LOOPBACK")
            },
        ),
        check(
            "config",
            if config_valid { "ok" } else { "fail" },
            if config_valid {
                "Saved configuration matches the running configuration."
            } else {
                "Saved configuration differs from the running configuration."
            },
            if config_valid { None } else { Some("DIAG_RESTART_REQUIRED") },
        ),
        check(
            "credentials",
            if missing_credentials.is_empty() { "ok" } else { "warn" },
            &format!("{} upstream(s) without credentials", missing_credentials.len()),
            if missing_credentials.is_empty() {
                None
            } else {
                Some("DIAG_MISSING_CREDENTIALS")
            },
        ),
        check(
            "providers",
            if unreachable.is_empty() { "ok" } else { "warn" },
            &format!("{reachable}/{checked} provider(s) reachable"),
            if unreachable.is_empty() {
                None
            } else {
                Some("DIAG_PROVIDER_UNREACHABLE")
            },
        ),
        check(
            "models",
            if models.is_empty() { "warn" } else { "ok" },
            &format!("{} model(s) available", models.len()),
            if models.is_empty() {
                Some("DIAG_NO_MODELS")
            } else {
                None
            },
        ),
        check(
            "agent_wiring",
            if gateway_key && !models.is_empty() {
                "ok"
            } else {
                "warn"
            },
            "Agent wiring prerequisites",
            if gateway_key && !models.is_empty() {
                None
            } else {
                Some("DIAG_WIRING_INCOMPLETE")
            },
        ),
    ];
    axum::Json(json!({
        "status": if checks.iter().any(|entry| entry["status"] == "fail") { "fail" }
            else if checks.iter().any(|entry| entry["status"] == "warn") { "warn" }
            else { "ok" },
        "checkedAtMs": now_millis(),
        "checks": checks,
        "missingCredentials": missing_credentials,
        "unreachableProviders": unreachable,
    }))
    .into_response()
}

fn check(id: &str, status: &str, detail: &str, suggestion: Option<&str>) -> Value {
    json!({
        "id": id,
        "status": status,
        "detail": detail,
        "suggestion": suggestion,
    })
}

pub async fn export_handler(
    State(state): State<Arc<AppState>>,
    Extension(_request_id): Extension<RequestId>,
) -> Response {
    let config = match &state.config_path {
        Some(path) if path.exists() => Config::load_from_path(path).unwrap_or_else(|_| state.runtime().config.clone()),
        _ => state.runtime().config.clone(),
    };
    let body = serde_json::to_vec_pretty(&config).unwrap_or_else(|_| b"{}".to_vec());
    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(
            axum::http::header::CONTENT_DISPOSITION,
            "attachment; filename=\"baton-config-export.json\"",
        )
        .body(axum::body::Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
