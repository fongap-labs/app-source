use crate::config::{CORE_CAPABILITIES, Config, HealthStatus, Protocol, UpstreamConfig};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct RouteCandidate {
    pub upstream: UpstreamConfig,
    pub health: HealthStatus,
    pub cooldown_until: Option<Instant>,
    pub remaining_quota: Option<f64>,
    pub resolved_model: String,
}

impl RouteCandidate {
    pub fn outbound_model(&self) -> String {
        self.upstream
            .model_map
            .get(&self.resolved_model)
            .cloned()
            .unwrap_or_else(|| self.resolved_model.clone())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CandidateView {
    pub id: String,
    pub protocol: Protocol,
    pub health: HealthStatus,
    pub priority: u32,
    pub weight: u32,
    pub remaining_quota: Option<f64>,
    pub cooldown: bool,
    pub accounts: usize,
    pub upstream_configured: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteDecision {
    pub decision: String,
    pub model: String,
    pub primary: Option<String>,
    pub fallbacks: Vec<String>,
    pub candidates: Vec<CandidateView>,
    pub reason: Option<String>,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SelectedAccount {
    pub id: String,
    pub auth: crate::config::AuthConfig,
    pub quota: Option<f64>,
}

struct Bucket {
    tokens: f64,
    capacity: f64,
    last: Instant,
}

#[derive(Default)]
struct UpstreamState {
    consecutive_failures: u32,
    cooldown_until: Option<Instant>,
    total_requests: u64,
    total_failures: u64,
    account_cursor: u64,
    bucket: Option<Bucket>,
}

pub struct RuntimeRouter {
    states: Mutex<HashMap<String, UpstreamState>>,
}

impl Default for RuntimeRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeRouter {
    pub fn new() -> Self {
        Self {
            states: Mutex::new(HashMap::new()),
        }
    }

    pub fn resolve_entitlements(config: &Config) -> Vec<String> {
        let Some(entitlements) = &config.entitlements else {
            return CORE_CAPABILITIES
                .iter()
                .map(|entry| (*entry).to_string())
                .collect();
        };
        if !matches!(entitlements.member.status.as_str(), "active" | "trialing") {
            return Vec::new();
        }
        let Some(plan) = entitlements.plans.get(&entitlements.member.plan_id) else {
            return Vec::new();
        };
        if plan.id != entitlements.member.plan_id {
            return Vec::new();
        }
        plan.capabilities.clone()
    }

    pub fn has_capability(config: &Config, capability: &str) -> bool {
        if config.entitlements.is_none() && !config.routing.require_entitlements {
            return true;
        }
        Self::resolve_entitlements(config)
            .iter()
            .any(|entry| entry == capability)
    }

    fn state_for<'a>(
        states: &'a mut HashMap<String, UpstreamState>,
        id: &str,
    ) -> &'a mut UpstreamState {
        states.entry(id.to_string()).or_default()
    }

    pub fn candidates(&self, config: &Config, model: &str, now: Instant) -> Vec<RouteCandidate> {
        let resolved = config.resolve_model(model);
        let states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut result = self.collect_eligible(config, &resolved, &states, now);
        result.sort_by(compare_candidates);
        result
    }

    fn collect_eligible(
        &self,
        config: &Config,
        resolved: &str,
        states: &HashMap<String, UpstreamState>,
        now: Instant,
    ) -> Vec<RouteCandidate> {
        let mut result = Vec::new();
        for upstream in &config.upstreams {
            if !upstream.enabled || upstream.health == HealthStatus::Down {
                continue;
            }
            let supports = upstream
                .models
                .iter()
                .any(|entry| entry == resolved || entry == "*")
                || upstream.model_map.contains_key(resolved);
            if !supports {
                continue;
            }
            if upstream.quota.is_some_and(|quota| quota <= 0.0) {
                continue;
            }
            let state = states.get(&upstream.id);
            let cooldown_until = state.and_then(|entry| entry.cooldown_until);
            if cooldown_until.is_some_and(|until| until > now) {
                continue;
            }
            let accounts: Vec<&crate::config::AccountConfig> = upstream
                .accounts
                .iter()
                .filter(|account| {
                    account.enabled && !account.quota.is_some_and(|quota| quota <= 0.0)
                })
                .collect();
            if !upstream.accounts.is_empty() && accounts.is_empty() {
                continue;
            }
            result.push(RouteCandidate {
                upstream: upstream.clone(),
                health: upstream.health,
                cooldown_until,
                remaining_quota: upstream.quota,
                resolved_model: resolved.to_string(),
            });
        }
        result
    }

    pub fn route_preview(&self, config: &Config, model: &str) -> RouteDecision {
        let resolved = config.resolve_model(model);
        if config.is_model_disabled(&resolved) {
            return RouteDecision {
                decision: "deny".to_string(),
                model: resolved,
                primary: None,
                fallbacks: Vec::new(),
                candidates: Vec::new(),
                reason: Some("model-disabled".to_string()),
                error_code: Some("MODEL_DISABLED".to_string()),
            };
        }
        if !Self::has_capability(config, "smart-routing") {
            return RouteDecision {
                decision: "deny".to_string(),
                model: resolved,
                primary: None,
                fallbacks: Vec::new(),
                candidates: Vec::new(),
                reason: Some("missing-entitlement".to_string()),
                error_code: Some("MISSING_ENTITLEMENT".to_string()),
            };
        }
        let now = Instant::now();
        let states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut candidates = self.collect_eligible(config, &resolved, &states, now);
        candidates.sort_by(compare_candidates);
        let views = candidates
            .iter()
            .map(|candidate| CandidateView {
                id: candidate.upstream.id.clone(),
                protocol: candidate.upstream.protocol,
                health: candidate.health,
                priority: candidate.upstream.priority,
                weight: candidate.upstream.weight,
                remaining_quota: candidate.remaining_quota,
                cooldown: candidate.cooldown_until.is_some_and(|until| until > now),
                accounts: candidate
                    .upstream
                    .accounts
                    .iter()
                    .filter(|account| account.enabled)
                    .count(),
                upstream_configured: candidate.upstream.base_url.is_some(),
            })
            .collect::<Vec<_>>();
        if views.is_empty() {
            return RouteDecision {
                decision: "deny".to_string(),
                model: resolved,
                primary: None,
                fallbacks: Vec::new(),
                candidates: views,
                reason: Some("no-available-provider".to_string()),
                error_code: Some("NO_AVAILABLE_PROVIDER".to_string()),
            };
        }
        let primary = views[0].id.clone();
        let fallbacks = views.iter().skip(1).map(|entry| entry.id.clone()).collect();
        RouteDecision {
            decision: "route".to_string(),
            model: resolved,
            primary: Some(primary),
            fallbacks,
            candidates: views,
            reason: None,
            error_code: None,
        }
    }

    pub fn ordered_candidates(
        &self,
        config: &Config,
        model: &str,
    ) -> Result<Vec<RouteCandidate>, RouteError> {
        if !Self::has_capability(config, "api-gateway") {
            return Err(RouteError::MissingEntitlement("api-gateway"));
        }
        if !Self::has_capability(config, "smart-routing") {
            return Err(RouteError::MissingEntitlement("smart-routing"));
        }
        let resolved = config.resolve_model(model);
        if config.is_model_disabled(&resolved) {
            return Err(RouteError::NoAvailableProvider);
        }
        let now = Instant::now();
        let states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut candidates = Vec::new();
        for upstream in config.upstreams.clone() {
            if !upstream.enabled || upstream.health == HealthStatus::Down {
                continue;
            }
            let supports = upstream
                .models
                .iter()
                .any(|entry| entry == &resolved || entry == "*")
                || upstream.model_map.contains_key(&resolved);
            if !supports {
                continue;
            }
            if upstream.quota.is_some_and(|quota| quota <= 0.0) {
                continue;
            }
            let state = states.get(&upstream.id);
            if state
                .and_then(|entry| entry.cooldown_until)
                .is_some_and(|until| until > now)
            {
                continue;
            }
            if !upstream.accounts.is_empty() {
                let available = upstream.accounts.iter().any(|account| {
                    account.enabled && !account.quota.is_some_and(|quota| quota <= 0.0)
                });
                if !available {
                    continue;
                }
            }
            candidates.push(RouteCandidate {
                remaining_quota: upstream.quota,
                health: upstream.health,
                resolved_model: resolved.clone(),
                upstream,
                cooldown_until: state.and_then(|entry| entry.cooldown_until),
            });
        }
        candidates.sort_by(compare_candidates);
        if candidates.is_empty() {
            return Err(RouteError::NoAvailableProvider);
        }
        Ok(candidates)
    }

    pub fn select_account(&self, upstream: &UpstreamConfig) -> Option<SelectedAccount> {
        if upstream.accounts.is_empty() {
            return Some(SelectedAccount {
                id: "default".to_string(),
                auth: upstream.auth.clone(),
                quota: upstream.quota,
            });
        }
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state = Self::state_for(&mut states, &upstream.id);
        let mut accounts: Vec<&crate::config::AccountConfig> = upstream
            .accounts
            .iter()
            .filter(|account| account.enabled && !account.quota.is_some_and(|quota| quota <= 0.0))
            .collect();
        accounts.sort_by(|left, right| left.id.cmp(&right.id));
        if accounts.is_empty() {
            return None;
        }
        let total_weight: u64 = accounts.iter().map(|account| account.weight as u64).sum();
        if total_weight == 0 {
            return None;
        }
        let slot = state.account_cursor % total_weight;
        state.account_cursor = state.account_cursor.wrapping_add(1);
        let mut cursor = 0u64;
        for account in accounts {
            cursor += account.weight as u64;
            if slot < cursor {
                return Some(SelectedAccount {
                    id: account.id.clone(),
                    auth: account.auth.clone(),
                    quota: account.quota,
                });
            }
        }
        None
    }

    pub fn try_acquire_rate_limit(&self, upstream: &UpstreamConfig, now: Instant) -> bool {
        let Some(rate) = upstream.rate_limit_rps else {
            return true;
        };
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state = Self::state_for(&mut states, &upstream.id);
        let capacity = rate.max(1.0);
        let bucket = state.bucket.get_or_insert(Bucket {
            tokens: capacity,
            capacity,
            last: now,
        });
        let elapsed = now.saturating_duration_since(bucket.last).as_secs_f64();
        if elapsed > 0.0 {
            bucket.tokens = (bucket.tokens + elapsed * rate).min(bucket.capacity);
            bucket.last = now;
        }
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn record_attempt(&self, upstream_id: &str) {
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state = Self::state_for(&mut states, upstream_id);
        state.total_requests = state.total_requests.saturating_add(1);
    }

    pub fn record_success(&self, upstream_id: &str) {
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state = Self::state_for(&mut states, upstream_id);
        state.consecutive_failures = 0;
        state.cooldown_until = None;
    }

    pub fn record_failure(
        &self,
        upstream_id: &str,
        threshold: u32,
        cooldown_ms: u64,
        now: Instant,
    ) {
        let mut states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let state = Self::state_for(&mut states, upstream_id);
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        state.total_failures = state.total_failures.saturating_add(1);
        if state.consecutive_failures >= threshold {
            state.cooldown_until = Some(now + Duration::from_millis(cooldown_ms));
        }
    }

    pub fn upstream_health_snapshot(&self, config: &Config, now: Instant) -> Vec<UpstreamHealth> {
        let states = self
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        config
            .upstreams
            .iter()
            .map(|upstream| {
                let state = states.get(&upstream.id);
                let cooldown_ms = state
                    .and_then(|entry| entry.cooldown_until)
                    .and_then(|until| until.checked_duration_since(now))
                    .map(|duration| duration.as_millis() as u64);
                let cooldown_active = cooldown_ms.is_some_and(|value| value > 0);
                let health = if cooldown_active {
                    "degraded"
                } else if !upstream.enabled || upstream.health == HealthStatus::Down {
                    "down"
                } else {
                    upstream.health.as_str()
                };
                UpstreamHealth {
                    id: upstream.id.clone(),
                    protocol: upstream.protocol,
                    health: health.to_string(),
                    priority: upstream.priority,
                    weight: upstream.weight,
                    enabled: upstream.enabled,
                    models: upstream.models.clone(),
                    remaining_quota: upstream.quota,
                    timeout_ms: upstream.timeout_ms,
                    cooldown_ms,
                    requests: state.map(|entry| entry.total_requests).unwrap_or(0),
                    failures: state.map(|entry| entry.total_failures).unwrap_or(0),
                    consecutive_failures: state
                        .map(|entry| entry.consecutive_failures)
                        .unwrap_or(0),
                    rate_limit_rps: upstream.rate_limit_rps,
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UpstreamHealth {
    pub id: String,
    pub protocol: Protocol,
    pub health: String,
    pub priority: u32,
    pub weight: u32,
    pub enabled: bool,
    pub models: Vec<String>,
    pub remaining_quota: Option<f64>,
    pub timeout_ms: u64,
    pub cooldown_ms: Option<u64>,
    pub requests: u64,
    pub failures: u64,
    pub consecutive_failures: u32,
    pub rate_limit_rps: Option<f64>,
}

fn compare_candidates(left: &RouteCandidate, right: &RouteCandidate) -> std::cmp::Ordering {
    let health_rank = |health: HealthStatus| match health {
        HealthStatus::Healthy => 0u8,
        HealthStatus::Degraded => 1,
        HealthStatus::Down => 2,
    };
    left.upstream
        .priority
        .cmp(&right.upstream.priority)
        .then_with(|| health_rank(left.health).cmp(&health_rank(right.health)))
        .then_with(|| right.upstream.weight.cmp(&left.upstream.weight))
        .then_with(|| left.upstream.id.cmp(&right.upstream.id))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    MissingEntitlement(&'static str),
    NoAvailableProvider,
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingEntitlement(capability) => {
                write!(formatter, "missing entitlement: {capability}")
            }
            Self::NoAvailableProvider => formatter.write_str("no available provider"),
        }
    }
}
