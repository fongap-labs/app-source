use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub mod credential;
pub mod presets;
pub use credential::resolve_keyring_secret;
pub use credential::{resolve_optional_secret, resolve_required_secret};

pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const APP_VERSION: &str = env!("BATON_VERSION");
pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 8787;
pub const ENV_CONFIG: &str = "BATON_CONFIG";
pub const LEGACY_ENV_CONFIG: &str = "BATON_GATEWAY_CONFIG";
pub const ENV_HOST: &str = "BATON_HOST";
pub const ENV_PORT: &str = "BATON_PORT";
pub const ENV_DATA_DIR: &str = "BATON_DATA_DIR";
pub const ENV_ADMIN_TOKEN: &str = "BATON_ADMIN_TOKEN";
pub const ENV_ADMIN_TOKEN_FILE: &str = "BATON_ADMIN_TOKEN_FILE";
pub const ENV_GATEWAY_KEY: &str = "BATON_GATEWAY_KEY";
pub const ENV_GATEWAY_KEY_FILE: &str = "BATON_GATEWAY_KEY_FILE";
pub const ENV_PROXY: &str = "BATON_PROXY";
pub const ENV_CA_FILE: &str = "BATON_CA_FILE";
pub const ENV_PRIVACY_RULES: &str = "BATON_PRIVACY_RULES";
pub const ENV_ALLOWED_HOSTS: &str = "BATON_ALLOWED_HOSTS";
pub const ENV_GATEWAY_URL: &str = "BATON_GATEWAY_URL";
pub const ENV_LOG: &str = "BATON_LOG";

pub const CORE_CAPABILITIES: &[&str] = &[
    "entitlements",
    "api-gateway",
    "smart-routing",
    "agent-access",
    "conversation-masking",
    "client-ui",
];

const FORBIDDEN_HEADERS: &[&str] = &[
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "upgrade",
    "proxy-authorization",
    "authorization",
    "x-api-key",
    "x-goog-api-key",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

impl ConfigError {
    pub fn new(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} at {}: {}",
            self.code, self.path, self.message
        )
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Openai,
    Anthropic,
    Gemini,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Healthy,
    Degraded,
    Down,
}

impl HealthStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Down => "down",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub network: NetworkConfig,
    #[serde(default)]
    pub routing: RoutingConfig,
    #[serde(default)]
    pub privacy: PrivacyConfig,
    #[serde(default)]
    pub limits: LimitsConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub models: Vec<ModelConfig>,
    #[serde(default)]
    pub model_aliases: BTreeMap<String, String>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub upstreams: Vec<UpstreamConfig>,
    #[serde(default)]
    pub subscriptions: Vec<SubscriptionAccountConfig>,
    #[serde(default)]
    pub entitlements: Option<EntitlementsConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            server: ServerConfig::default(),
            network: NetworkConfig::default(),
            routing: RoutingConfig::default(),
            privacy: PrivacyConfig::default(),
            limits: LimitsConfig::default(),
            storage: StorageConfig::default(),
            models: Vec::new(),
            model_aliases: BTreeMap::new(),
            default_model: None,
            upstreams: Vec::new(),
            subscriptions: Vec::new(),
            entitlements: None,
        }
    }
}

fn default_schema_version() -> u32 {
    CONFIG_SCHEMA_VERSION
}

fn default_host() -> String {
    DEFAULT_HOST.to_string()
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

fn default_allowed_hosts() -> Vec<String> {
    vec![
        "127.0.0.1".to_string(),
        "localhost".to_string(),
        "::1".to_string(),
        "[::1]".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_allowed_hosts")]
    pub allowed_hosts: Vec<String>,
    #[serde(default)]
    pub admin_token_env: Option<String>,
    #[serde(default)]
    pub admin_token_file: Option<PathBuf>,
    #[serde(default)]
    pub admin_token_keyring_service: Option<String>,
    #[serde(default)]
    pub admin_token_keyring_account: Option<String>,
    #[serde(default)]
    pub gateway_key_env: Option<String>,
    #[serde(default)]
    pub gateway_key_file: Option<PathBuf>,
    #[serde(default)]
    pub gateway_key_keyring_service: Option<String>,
    #[serde(default)]
    pub gateway_key_keyring_account: Option<String>,
    #[serde(default)]
    pub secure_cookies: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            allowed_hosts: default_allowed_hosts(),
            admin_token_env: None,
            admin_token_file: None,
            admin_token_keyring_service: None,
            admin_token_keyring_account: None,
            gateway_key_env: None,
            gateway_key_file: None,
            gateway_key_keyring_service: None,
            gateway_key_keyring_account: None,
            secure_cookies: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NetworkConfig {
    #[serde(default)]
    pub proxy: Option<String>,
    #[serde(default)]
    pub custom_ca_file: Option<PathBuf>,
    #[serde(default = "default_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    #[serde(default = "default_pool_idle_per_host")]
    pub pool_idle_per_host: usize,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            proxy: None,
            custom_ca_file: None,
            connect_timeout_ms: default_connect_timeout_ms(),
            pool_idle_per_host: default_pool_idle_per_host(),
        }
    }
}

fn default_connect_timeout_ms() -> u64 {
    10_000
}

fn default_pool_idle_per_host() -> usize {
    8
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMode {
    #[default]
    PreferMembership,
    PreferApi,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RoutingConfig {
    #[serde(default = "default_max_attempts")]
    pub max_attempts: usize,
    #[serde(default = "default_cooldown_ms")]
    pub cooldown_ms: u64,
    #[serde(default = "default_failure_threshold")]
    pub failure_threshold: u32,
    #[serde(default = "default_upstream_timeout_ms")]
    pub default_timeout_ms: u64,
    #[serde(default)]
    pub require_entitlements: bool,
    #[serde(default)]
    pub mode: RoutingMode,
    #[serde(default)]
    pub allow_paid_fallback: bool,
    #[serde(default = "default_true")]
    pub session_affinity: bool,
    #[serde(default = "default_session_affinity_ttl_ms")]
    pub session_affinity_ttl_ms: u64,
    #[serde(default)]
    pub manual_upstream_id: Option<String>,
}

fn default_session_affinity_ttl_ms() -> u64 {
    3_600_000
}

impl Default for RoutingConfig {
    fn default() -> Self {
        Self {
            max_attempts: default_max_attempts(),
            cooldown_ms: default_cooldown_ms(),
            failure_threshold: default_failure_threshold(),
            default_timeout_ms: default_upstream_timeout_ms(),
            require_entitlements: false,
            mode: RoutingMode::default(),
            allow_paid_fallback: false,
            session_affinity: true,
            session_affinity_ttl_ms: default_session_affinity_ttl_ms(),
            manual_upstream_id: None,
        }
    }
}

fn default_max_attempts() -> usize {
    3
}

fn default_cooldown_ms() -> u64 {
    30_000
}

fn default_failure_threshold() -> u32 {
    3
}

fn default_upstream_timeout_ms() -> u64 {
    30_000
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PrivacyMode {
    Off,
    #[default]
    Standard,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CustomPrivacyRule {
    pub kind: String,
    pub pattern: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PrivacyConfig {
    #[serde(default = "default_privacy_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub mode: PrivacyMode,
    #[serde(default)]
    pub external_rules_file: Option<PathBuf>,
    #[serde(default)]
    pub custom_rules: Vec<CustomPrivacyRule>,
    #[serde(default = "default_true")]
    pub mask_tool_arguments: bool,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            enabled: default_privacy_enabled(),
            mode: PrivacyMode::Standard,
            external_rules_file: None,
            custom_rules: Vec::new(),
            mask_tool_arguments: true,
        }
    }
}

fn default_privacy_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LimitsConfig {
    #[serde(default = "default_max_request_bytes")]
    pub max_request_bytes: usize,
    #[serde(default = "default_max_response_bytes")]
    pub max_response_bytes: usize,
    #[serde(default = "default_max_concurrent_requests")]
    pub max_concurrent_requests: usize,
    #[serde(default = "default_max_logs")]
    pub max_logs: usize,
    #[serde(default = "default_max_mask_entries")]
    pub max_mask_entries: usize,
    #[serde(default = "default_max_history")]
    pub max_history: usize,
    #[serde(default = "default_max_mask_preview_chars")]
    pub max_mask_preview_chars: usize,
    #[serde(default = "default_max_model_chars")]
    pub max_model_chars: usize,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            max_request_bytes: default_max_request_bytes(),
            max_response_bytes: default_max_response_bytes(),
            max_concurrent_requests: default_max_concurrent_requests(),
            max_logs: default_max_logs(),
            max_mask_entries: default_max_mask_entries(),
            max_history: default_max_history(),
            max_mask_preview_chars: default_max_mask_preview_chars(),
            max_model_chars: default_max_model_chars(),
        }
    }
}

fn default_max_mask_preview_chars() -> usize {
    20_000
}

fn default_max_model_chars() -> usize {
    200
}

fn default_max_request_bytes() -> usize {
    1_048_576
}

fn default_max_response_bytes() -> usize {
    16_777_216
}

fn default_max_concurrent_requests() -> usize {
    64
}

fn default_max_logs() -> usize {
    200
}

fn default_max_mask_entries() -> usize {
    1024
}

fn default_max_history() -> usize {
    200
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StorageConfig {
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub persist_usage: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ModelConfig {
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct AuthConfig {
    #[serde(default)]
    pub key_env: Option<String>,
    #[serde(default)]
    pub key_file: Option<PathBuf>,
    #[serde(default)]
    pub keyring_service: Option<String>,
    #[serde(default)]
    pub keyring_account: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AccountConfig {
    pub id: String,
    #[serde(default = "default_account_weight")]
    pub weight: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub quota: Option<f64>,
}

fn default_account_weight() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UpstreamConfig {
    pub id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    pub protocol: Protocol,
    #[serde(default)]
    pub base_url: Option<String>,
    pub models: Vec<String>,
    #[serde(default)]
    pub model_map: BTreeMap<String, String>,
    #[serde(default = "default_priority")]
    pub priority: u32,
    #[serde(default = "default_weight")]
    pub weight: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_health")]
    pub health: HealthStatus,
    #[serde(default)]
    pub quota: Option<f64>,
    #[serde(default = "default_upstream_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default)]
    pub rate_limit_rps: Option<f64>,
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub accounts: Vec<AccountConfig>,
    #[serde(skip)]
    pub legacy_headers: BTreeMap<String, String>,
}

fn default_priority() -> u32 {
    100
}

fn default_weight() -> u32 {
    1
}

fn default_health() -> HealthStatus {
    HealthStatus::Healthy
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SubscriptionAccountConfig {
    pub id: String,
    pub provider: String,
    #[serde(default)]
    pub email: Option<String>,
    pub upstream_id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EntitlementsConfig {
    pub member: MemberConfig,
    pub plans: BTreeMap<String, PlanConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MemberConfig {
    pub status: String,
    #[serde(rename = "planId")]
    pub plan_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlanConfig {
    pub id: String,
    pub capabilities: Vec<String>,
}

impl Config {
    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        let raw = fs::read_to_string(path)
            .map_err(|error| ConfigError::new("CONFIG_READ_FAILED", "config", error.to_string()))?;
        let value: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|_| ConfigError::new("CONFIG_INVALID_JSON", "config", "invalid JSON"))?;
        Self::from_value(value)
    }

    pub fn from_value(value: serde_json::Value) -> Result<Self, ConfigError> {
        let object = value.as_object().ok_or_else(|| {
            ConfigError::new(
                "CONFIG_INVALID_TYPE",
                "config",
                "configuration must be an object",
            )
        })?;
        let legacy = object.get("schema_version").is_none()
            && (object.contains_key("providers")
                || object.contains_key("member")
                || object.contains_key("plans")
                || object.contains_key("masking")
                || object
                    .get("upstreams")
                    .map(|entry| entry.is_object())
                    .unwrap_or(false));
        let config = if legacy {
            Self::from_legacy_object(object)?
        } else {
            serde_json::from_value::<Config>(value).map_err(|error| {
                ConfigError::new("CONFIG_SCHEMA_INVALID", "config", error.to_string())
            })?
        };
        config.normalized()
    }

    pub fn from_legacy_object(
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<Self, ConfigError> {
        let allowed = ["member", "plans", "providers", "upstreams", "masking"];
        for key in object.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(ConfigError::new(
                    "CONFIG_UNKNOWN_FIELD",
                    key,
                    "unknown legacy configuration field",
                ));
            }
        }
        let mut config = Config::default();
        config.privacy.enabled = false;
        if let Some(masking) = object.get("masking") {
            let enabled = masking.as_bool().ok_or_else(|| {
                ConfigError::new("CONFIG_INVALID_VALUE", "masking", "must be a boolean")
            })?;
            config.privacy.enabled = enabled;
        }
        if let Some(member) = object.get("member") {
            let member_value = member.as_object().ok_or_else(|| {
                ConfigError::new("CONFIG_INVALID_VALUE", "member", "must be an object")
            })?;
            let status = member_value
                .get("status")
                .and_then(|entry| entry.as_str())
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .ok_or_else(|| {
                    ConfigError::new("CONFIG_INVALID_VALUE", "member.status", "must be non-empty")
                })?;
            let plan_id = member_value
                .get("planId")
                .and_then(|entry| entry.as_str())
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .ok_or_else(|| {
                    ConfigError::new("CONFIG_INVALID_VALUE", "member.planId", "must be non-empty")
                })?;
            let plans_value = object
                .get("plans")
                .and_then(|entry| entry.as_object())
                .ok_or_else(|| {
                    ConfigError::new("CONFIG_INVALID_VALUE", "plans", "must be an object")
                })?;
            let mut plans = BTreeMap::new();
            for (key, plan_value) in plans_value {
                let plan: PlanConfig =
                    serde_json::from_value(plan_value.clone()).map_err(|error| {
                        ConfigError::new(
                            "CONFIG_SCHEMA_INVALID",
                            format!("plans.{key}"),
                            error.to_string(),
                        )
                    })?;
                plans.insert(key.clone(), plan);
            }
            config.entitlements = Some(EntitlementsConfig {
                member: MemberConfig {
                    status: status.to_string(),
                    plan_id: plan_id.to_string(),
                },
                plans,
            });
        }
        let upstreams_value = object.get("upstreams");
        if let Some(providers) = object.get("providers") {
            let providers = providers.as_array().ok_or_else(|| {
                ConfigError::new("CONFIG_INVALID_VALUE", "providers", "must be an array")
            })?;
            let upstreams = upstreams_value
                .map(|entry| {
                    entry.as_object().cloned().ok_or_else(|| {
                        ConfigError::new("CONFIG_INVALID_VALUE", "upstreams", "must be an object")
                    })
                })
                .transpose()?
                .unwrap_or_default();
            for (index, provider) in providers.iter().enumerate() {
                let path = format!("providers[{index}]");
                let provider = provider.as_object().ok_or_else(|| {
                    ConfigError::new("CONFIG_INVALID_VALUE", &path, "must be an object")
                })?;
                let id = provider
                    .get("id")
                    .and_then(|entry| entry.as_str())
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                    .ok_or_else(|| {
                        ConfigError::new(
                            "CONFIG_INVALID_VALUE",
                            format!("{path}.id"),
                            "must be non-empty",
                        )
                    })?
                    .to_string();
                let models = provider
                    .get("models")
                    .and_then(|entry| entry.as_array())
                    .map(|entries| {
                        entries
                            .iter()
                            .filter_map(|entry| entry.as_str().map(str::trim))
                            .filter(|entry| !entry.is_empty())
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let priority = provider
                    .get("priority")
                    .and_then(|entry| entry.as_u64())
                    .and_then(|value| u32::try_from(value).ok())
                    .unwrap_or(100);
                let weight = provider
                    .get("weight")
                    .and_then(|entry| entry.as_u64())
                    .and_then(|value| u32::try_from(value).ok())
                    .unwrap_or(1);
                let enabled = provider
                    .get("enabled")
                    .and_then(|entry| entry.as_bool())
                    .unwrap_or(true);
                let health = match provider.get("health").and_then(|entry| entry.as_str()) {
                    Some("degraded") => HealthStatus::Degraded,
                    Some("down") => HealthStatus::Down,
                    _ => HealthStatus::Healthy,
                };
                let quota = provider
                    .get("remainingQuota")
                    .and_then(|entry| entry.as_f64());
                let (base_url, timeout_ms, headers, legacy_headers) = match upstreams.get(&id) {
                    Some(upstream) => {
                        let upstream = upstream.as_object().ok_or_else(|| {
                            ConfigError::new(
                                "CONFIG_INVALID_VALUE",
                                format!("upstreams.{id}"),
                                "must be an object",
                            )
                        })?;
                        let base_url = upstream
                            .get("baseUrl")
                            .and_then(|entry| entry.as_str())
                            .map(|entry| entry.trim().to_string());
                        let timeout_ms = upstream
                            .get("timeoutMs")
                            .and_then(|entry| entry.as_u64())
                            .unwrap_or_else(default_upstream_timeout_ms);
                        let mut headers = BTreeMap::new();
                        let mut legacy_headers = BTreeMap::new();
                        if let Some(raw_headers) = upstream.get("headers") {
                            let raw_headers = raw_headers.as_object().ok_or_else(|| {
                                ConfigError::new(
                                    "CONFIG_INVALID_VALUE",
                                    format!("upstreams.{id}.headers"),
                                    "must be an object",
                                )
                            })?;
                            for (name, value) in raw_headers {
                                let value = value.as_str().ok_or_else(|| {
                                    ConfigError::new(
                                        "CONFIG_INVALID_VALUE",
                                        format!("upstreams.{id}.headers.{name}"),
                                        "must be a string",
                                    )
                                })?;
                                let lowered = name.to_ascii_lowercase();
                                if is_sensitive_header(&lowered) {
                                    legacy_headers.insert(lowered, value.to_string());
                                } else {
                                    headers.insert(lowered, value.to_string());
                                }
                            }
                        }
                        (base_url, timeout_ms, headers, legacy_headers)
                    }
                    None => (
                        None,
                        default_upstream_timeout_ms(),
                        BTreeMap::new(),
                        BTreeMap::new(),
                    ),
                };
                config.upstreams.push(UpstreamConfig {
                    id,
                    display_name: None,
                    protocol: Protocol::Openai,
                    base_url,
                    models,
                    model_map: BTreeMap::new(),
                    priority,
                    weight,
                    enabled,
                    health,
                    quota,
                    timeout_ms,
                    rate_limit_rps: None,
                    auth: AuthConfig::default(),
                    headers,
                    accounts: Vec::new(),
                    legacy_headers,
                });
            }
        }
        Ok(config)
    }

    pub fn normalized(mut self) -> Result<Self, ConfigError> {
        self.validate()?;
        if self.privacy.mode == PrivacyMode::Off {
            self.privacy.enabled = false;
        }
        for upstream in &mut self.upstreams {
            if let Some(url) = &upstream.base_url {
                upstream.base_url = Some(normalize_base_url(
                    url,
                    &format!("upstreams.{}", upstream.id),
                )?);
            }
            upstream.models = dedupe_non_empty(
                upstream.models.clone(),
                &format!("upstreams.{}.models", upstream.id),
            )?;
            for header in upstream.headers.keys() {
                let lowered = header.to_ascii_lowercase();
                if is_sensitive_header(&lowered) {
                    return Err(ConfigError::new(
                        "CONFIG_CREDENTIAL_IN_HEADERS",
                        format!("upstreams.{}.headers.{header}", upstream.id),
                        "secret headers must use auth.key_env or auth.key_file",
                    ));
                }
            }
        }
        self.server.allowed_hosts = self
            .server
            .allowed_hosts
            .iter()
            .map(|entry| entry.trim().to_ascii_lowercase())
            .filter(|entry| !entry.is_empty())
            .collect();
        Ok(self)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema_version != CONFIG_SCHEMA_VERSION {
            return Err(ConfigError::new(
                "CONFIG_UNSUPPORTED_VERSION",
                "schema_version",
                format!("expected {CONFIG_SCHEMA_VERSION}"),
            ));
        }
        if self.server.host.trim().is_empty() {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "server.host",
                "must be non-empty",
            ));
        }
        if self.server.allowed_hosts.is_empty() {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "server.allowed_hosts",
                "must be non-empty",
            ));
        }
        for host in &self.server.allowed_hosts {
            if host.is_empty()
                || host.len() > 253
                || host
                    .chars()
                    .any(|character| character.is_whitespace() || character == '/')
            {
                return Err(ConfigError::new(
                    "CONFIG_INVALID_VALUE",
                    "server.allowed_hosts",
                    "invalid host entry",
                ));
            }
        }
        validate_optional_env(
            self.server.admin_token_env.as_deref(),
            "server.admin_token_env",
        )?;
        validate_optional_env(
            self.server.gateway_key_env.as_deref(),
            "server.gateway_key_env",
        )?;
        if let Some(path) = &self.server.admin_token_file {
            if path.as_os_str().is_empty() {
                return Err(ConfigError::new(
                    "CONFIG_INVALID_VALUE",
                    "server.admin_token_file",
                    "must be non-empty",
                ));
            }
        }
        if let Some(path) = &self.server.gateway_key_file {
            if path.as_os_str().is_empty() {
                return Err(ConfigError::new(
                    "CONFIG_INVALID_VALUE",
                    "server.gateway_key_file",
                    "must be non-empty",
                ));
            }
        }
        let admin_keyring = validate_keyring_pair(
            self.server.admin_token_keyring_service.as_deref(),
            self.server.admin_token_keyring_account.as_deref(),
            "server.admin_token_keyring",
        )?;
        let gateway_keyring = validate_keyring_pair(
            self.server.gateway_key_keyring_service.as_deref(),
            self.server.gateway_key_keyring_account.as_deref(),
            "server.gateway_key_keyring",
        )?;
        let admin_sources = self.server.admin_token_file.is_some() as u8
            + self.server.admin_token_env.is_some() as u8
            + admin_keyring as u8;
        if admin_sources > 1 {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "server.admin_token",
                "choose one of admin_token_env, admin_token_file or keyring",
            ));
        }
        let gateway_sources = self.server.gateway_key_file.is_some() as u8
            + self.server.gateway_key_env.is_some() as u8
            + gateway_keyring as u8;
        if gateway_sources > 1 {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "server.gateway_key",
                "choose one of gateway_key_env, gateway_key_file or keyring",
            ));
        }
        validate_proxy(self.network.proxy.as_deref())?;
        if !(100..=120_000).contains(&self.network.connect_timeout_ms) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "network.connect_timeout_ms",
                "must be between 100 and 120000",
            ));
        }
        if !(1..=128).contains(&self.network.pool_idle_per_host) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "network.pool_idle_per_host",
                "must be between 1 and 128",
            ));
        }
        if !(1..=10).contains(&self.routing.max_attempts) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "routing.max_attempts",
                "must be between 1 and 10",
            ));
        }
        if !(1_000..=600_000).contains(&self.routing.cooldown_ms) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "routing.cooldown_ms",
                "must be between 1000 and 600000",
            ));
        }
        if !(1..=100).contains(&self.routing.failure_threshold) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "routing.failure_threshold",
                "must be between 1 and 100",
            ));
        }
        if !(1..=600_000).contains(&self.routing.default_timeout_ms) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "routing.default_timeout_ms",
                "must be between 1 and 600000",
            ));
        }
        if !(60_000..=86_400_000).contains(&self.routing.session_affinity_ttl_ms) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "routing.session_affinity_ttl_ms",
                "must be between 60000 and 86400000",
            ));
        }
        if let Some(id) = &self.routing.manual_upstream_id {
            validate_non_empty(id, "routing.manual_upstream_id")?;
        }
        if self.privacy.custom_rules.len() > 64 {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "privacy.custom_rules",
                "at most 64 custom rules are allowed",
            ));
        }
        for (index, rule) in self.privacy.custom_rules.iter().enumerate() {
            let path = format!("privacy.custom_rules[{index}]");
            if rule.kind.is_empty()
                || rule.kind.len() > 64
                || !rule.kind.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            {
                return Err(ConfigError::new("CONFIG_INVALID_VALUE", format!("{path}.kind"), "invalid kind"));
            }
            if rule.pattern.is_empty() || rule.pattern.len() > 4096 {
                return Err(ConfigError::new("CONFIG_INVALID_VALUE", format!("{path}.pattern"), "invalid pattern length"));
            }
        }
        if self
            .privacy
            .external_rules_file
            .as_ref()
            .is_some_and(|path| path.as_os_str().is_empty())
        {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "privacy.external_rules_file",
                "must be non-empty",
            ));
        }
        if !(64..=67_108_864).contains(&self.limits.max_request_bytes) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_request_bytes",
                "out of range",
            ));
        }
        if !(64..=268_435_456).contains(&self.limits.max_response_bytes) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_response_bytes",
                "out of range",
            ));
        }
        if !(1..=4096).contains(&self.limits.max_concurrent_requests) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_concurrent_requests",
                "out of range",
            ));
        }
        if !(1..=10_000).contains(&self.limits.max_logs) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_logs",
                "out of range",
            ));
        }
        if !(1..=100_000).contains(&self.limits.max_mask_entries) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_mask_entries",
                "out of range",
            ));
        }
        if !(1..=10_000).contains(&self.limits.max_history) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_history",
                "out of range",
            ));
        }
        if !(1..=1_000_000).contains(&self.limits.max_mask_preview_chars) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_mask_preview_chars",
                "out of range",
            ));
        }
        if !(1..=2_000).contains(&self.limits.max_model_chars) {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                "limits.max_model_chars",
                "out of range",
            ));
        }

        let mut model_ids = std::collections::BTreeSet::new();
        for (index, model) in self.models.iter().enumerate() {
            validate_identifier(&model.id, &format!("models[{index}].id"))?;
            if !model_ids.insert(model.id.clone()) {
                return Err(ConfigError::new(
                    "CONFIG_DUPLICATE_MODEL",
                    format!("models[{index}].id"),
                    "duplicate model id",
                ));
            }
            for alias in &model.aliases {
                validate_non_empty(alias, &format!("models[{index}].aliases"))?;
            }
        }
        for (alias, target) in &self.model_aliases {
            validate_non_empty(alias, "model_aliases")?;
            validate_non_empty(target, &format!("model_aliases.{alias}"))?;
            if alias == target {
                return Err(ConfigError::new(
                    "CONFIG_INVALID_VALUE",
                    format!("model_aliases.{alias}"),
                    "alias must differ from target",
                ));
            }
        }

        if let Some(default) = &self.default_model {
            validate_non_empty(default, "default_model")?;
        }
        let mut model_ids = std::collections::BTreeSet::new();
        for (index, model) in self.models.iter().enumerate() {
            let path = format!("models[{index}]");
            validate_non_empty(&model.id, &format!("{path}.id"))?;
            if !model_ids.insert(model.id.clone()) {
                return Err(ConfigError::new(
                    "CONFIG_DUPLICATE_MODEL",
                    format!("{path}.id"),
                    "duplicate model id",
                ));
            }
            for alias in &model.aliases {
                validate_non_empty(alias, &format!("{path}.aliases"))?;
            }
        }

        let mut upstream_ids = std::collections::BTreeSet::new();
        for (index, upstream) in self.upstreams.iter().enumerate() {
            let path = format!("upstreams[{index}]");
            validate_identifier(&upstream.id, &format!("{path}.id"))?;
            if !upstream_ids.insert(upstream.id.clone()) {
                return Err(ConfigError::new(
                    "CONFIG_DUPLICATE_UPSTREAM",
                    format!("{path}.id"),
                    "duplicate upstream id",
                ));
            }
            if let Some(url) = &upstream.base_url {
                normalize_base_url(url, &format!("{path}.base_url"))?;
            }
            if upstream.models.is_empty() {
                return Err(ConfigError::new(
                    "CONFIG_MISSING_MODELS",
                    format!("{path}.models"),
                    "at least one model is required",
                ));
            }
            for model in &upstream.models {
                validate_non_empty(model, &format!("{path}.models"))?;
            }
            for (key, value) in &upstream.model_map {
                validate_non_empty(key, &format!("{path}.model_map"))?;
                validate_non_empty(value, &format!("{path}.model_map.{key}"))?;
            }
            if upstream.weight == 0 || upstream.weight > 10_000 {
                return Err(ConfigError::new(
                    "CONFIG_INVALID_VALUE",
                    format!("{path}.weight"),
                    "must be between 1 and 10000",
                ));
            }
            if let Some(quota) = upstream.quota {
                if !quota.is_finite() || quota < 0.0 {
                    return Err(ConfigError::new(
                        "CONFIG_INVALID_VALUE",
                        format!("{path}.quota"),
                        "must be a non-negative finite number",
                    ));
                }
            }
            if !(1..=600_000).contains(&upstream.timeout_ms) {
                return Err(ConfigError::new(
                    "CONFIG_INVALID_VALUE",
                    format!("{path}.timeout_ms"),
                    "out of range",
                ));
            }
            if let Some(rate) = upstream.rate_limit_rps {
                if !rate.is_finite() || rate <= 0.0 || rate > 100_000.0 {
                    return Err(ConfigError::new(
                        "CONFIG_INVALID_VALUE",
                        format!("{path}.rate_limit_rps"),
                        "out of range",
                    ));
                }
            }
            validate_auth(&upstream.auth, &format!("{path}.auth"))?;
            for (name, value) in &upstream.headers {
                validate_header(name, value, &format!("{path}.headers.{name}"))?;
            }
            let mut account_ids = std::collections::BTreeSet::new();
            for (account_index, account) in upstream.accounts.iter().enumerate() {
                let account_path = format!("{path}.accounts[{account_index}]");
                validate_identifier(&account.id, &format!("{account_path}.id"))?;
                if !account_ids.insert(account.id.clone()) {
                    return Err(ConfigError::new(
                        "CONFIG_DUPLICATE_ACCOUNT",
                        format!("{account_path}.id"),
                        "duplicate account id",
                    ));
                }
                if account.weight == 0 || account.weight > 10_000 {
                    return Err(ConfigError::new(
                        "CONFIG_INVALID_VALUE",
                        format!("{account_path}.weight"),
                        "out of range",
                    ));
                }
                validate_auth(&account.auth, &format!("{account_path}.auth"))?;
                if let Some(quota) = account.quota {
                    if !quota.is_finite() || quota < 0.0 {
                        return Err(ConfigError::new(
                            "CONFIG_INVALID_VALUE",
                            format!("{account_path}.quota"),
                            "out of range",
                        ));
                    }
                }
            }
        }
        if let Some(entitlements) = &self.entitlements {
            validate_non_empty(&entitlements.member.status, "entitlements.member.status")?;
            validate_non_empty(&entitlements.member.plan_id, "entitlements.member.planId")?;
            for (key, plan) in &entitlements.plans {
                validate_non_empty(key, "entitlements.plans")?;
                if plan.id != *key {
                    return Err(ConfigError::new(
                        "CONFIG_INVALID_VALUE",
                        format!("entitlements.plans.{key}.id"),
                        "plan id must match key",
                    ));
                }
                for capability in &plan.capabilities {
                    if !CORE_CAPABILITIES.contains(&capability.as_str()) {
                        return Err(ConfigError::new(
                            "CONFIG_INVALID_VALUE",
                            format!("entitlements.plans.{key}.capabilities"),
                            "unknown capability",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    pub fn effective_aliases(&self) -> BTreeMap<String, String> {
        let mut aliases = self.model_aliases.clone();
        for model in &self.models {
            if !model.enabled {
                continue;
            }
            for alias in &model.aliases {
                aliases
                    .entry(alias.clone())
                    .or_insert_with(|| model.id.clone());
            }
        }
        aliases
    }

    pub fn is_model_disabled(&self, model: &str) -> bool {
        self.models
            .iter()
            .any(|entry| entry.id == model && !entry.enabled)
    }

    pub fn resolve_model<'a>(&'a self, requested: &'a str) -> String {
        if requested == "default" {
            if let Some(default) = &self.default_model {
                return default.clone();
            }
        }
        let aliases = self.effective_aliases();
        match aliases.get(requested) {
            Some(target) => {
                let mut current = target.clone();
                for _ in 0..4 {
                    match aliases.get(&current) {
                        Some(next) if next != &current => current = next.clone(),
                        _ => break,
                    }
                }
                current
            }
            None => requested.to_string(),
        }
    }

    pub fn all_models(&self) -> Vec<String> {
        let mut models = std::collections::BTreeSet::new();
        for model in &self.models {
            if !model.enabled {
                continue;
            }
            models.insert(model.id.clone());
            for alias in &model.aliases {
                models.insert(alias.clone());
            }
        }
        for (alias, target) in &self.model_aliases {
            models.insert(alias.clone());
            models.insert(target.clone());
        }
        if let Some(default) = &self.default_model {
            models.insert("default".to_string());
            models.insert(default.clone());
        }
        for upstream in &self.upstreams {
            for model in &upstream.models {
                models.insert(model.clone());
            }
        }
        models.into_iter().collect()
    }

    pub fn data_dir(&self) -> PathBuf {
        if let Ok(value) = std::env::var(ENV_DATA_DIR) {
            if !value.trim().is_empty() {
                return PathBuf::from(value);
            }
        }
        if let Some(path) = &self.storage.data_dir {
            return path.clone();
        }
        let base = std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("XDG_DATA_HOME"))
            .or_else(|| std::env::var_os("HOME"))
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Baton")
    }
}

pub fn validate_optional_env(value: Option<&str>, path: &str) -> Result<(), ConfigError> {
    if let Some(name) = value {
        if name.is_empty()
            || !name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
            || name
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_digit())
        {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                path,
                "invalid environment variable name",
            ));
        }
    }
    Ok(())
}

pub fn validate_auth(auth: &AuthConfig, path: &str) -> Result<(), ConfigError> {
    let keyring = validate_keyring_pair(
        auth.keyring_service.as_deref(),
        auth.keyring_account.as_deref(),
        &format!("{path}.keyring"),
    )?;
    let sources = auth.key_env.is_some() as u8 + auth.key_file.is_some() as u8 + keyring as u8;
    if sources > 1 {
        return Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "choose one of key_env, key_file or keyring",
        ));
    }
    validate_optional_env(auth.key_env.as_deref(), &format!("{path}.key_env"))?;
    if let Some(file) = &auth.key_file {
        if file.as_os_str().is_empty() {
            return Err(ConfigError::new(
                "CONFIG_INVALID_VALUE",
                format!("{path}.key_file"),
                "must be non-empty",
            ));
        }
    }
    Ok(())
}

pub fn validate_keyring_pair(
    service: Option<&str>,
    account: Option<&str>,
    path: &str,
) -> Result<bool, ConfigError> {
    match (service, account) {
        (None, None) => Ok(false),
        (Some(service), Some(account)) => {
            validate_keyring_field(service, &format!("{path}_service"))?;
            validate_keyring_field(account, &format!("{path}_account"))?;
            Ok(true)
        }
        _ => Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "keyring service and account must be configured together",
        )),
    }
}

pub fn validate_keyring_field(value: &str, path: &str) -> Result<(), ConfigError> {
    if value.trim().is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
        return Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "invalid keyring identifier",
        ));
    }
    Ok(())
}

pub fn auth_has_secret(auth: &AuthConfig) -> bool {
    auth.key_env.is_some()
        || auth.key_file.is_some()
        || (auth.keyring_service.is_some() && auth.keyring_account.is_some())
}

pub fn resolve_auth_secret(auth: &AuthConfig) -> Result<Option<String>, String> {
    if let (Some(service), Some(account)) = (
        auth.keyring_service.as_deref(),
        auth.keyring_account.as_deref(),
    ) {
        return resolve_keyring_secret(service, account).map(Some);
    }
    resolve_optional_secret(auth.key_env.as_deref(), auth.key_file.as_deref())
}

pub fn is_sensitive_header(name: &str) -> bool {
    FORBIDDEN_HEADERS.contains(&name)
        || ["secret", "token", "key", "auth", "cookie"]
            .iter()
            .any(|term| name.contains(term))
}

pub fn validate_header(name: &str, value: &str, path: &str) -> Result<(), ConfigError> {
    let lowered = name.to_ascii_lowercase();
    if lowered.is_empty()
        || !lowered.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
    {
        return Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "invalid header name",
        ));
    }
    if is_sensitive_header(&lowered) {
        return Err(ConfigError::new(
            "CONFIG_CREDENTIAL_IN_HEADERS",
            path,
            "header is managed by Baton",
        ));
    }
    if value.contains('\r') || value.contains('\n') || value.len() > 8192 {
        return Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "invalid header value",
        ));
    }
    Ok(())
}

pub fn normalize_base_url(value: &str, path: &str) -> Result<String, ConfigError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "base url is empty",
        ));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| ConfigError::new("CONFIG_INVALID_URL", path, "invalid url"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(ConfigError::new(
            "CONFIG_INVALID_URL",
            path,
            "url must use http or https",
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ConfigError::new(
            "CONFIG_INVALID_URL",
            path,
            "url must not embed credentials",
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(ConfigError::new(
            "CONFIG_INVALID_URL",
            path,
            "url must not contain query or fragment",
        ));
    }
    let mut normalized = parsed.to_string();
    while normalized.ends_with('/') {
        normalized.pop();
    }
    Ok(normalized)
}

fn validate_proxy(value: Option<&str>) -> Result<(), ConfigError> {
    let Some(value) = value else {
        return Ok(());
    };
    let parsed = url::Url::parse(value).map_err(|_| {
        ConfigError::new("CONFIG_INVALID_URL", "network.proxy", "invalid proxy url")
    })?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h") {
        return Err(ConfigError::new(
            "CONFIG_INVALID_URL",
            "network.proxy",
            "unsupported proxy scheme",
        ));
    }
    if parsed.host_str().is_none() {
        return Err(ConfigError::new(
            "CONFIG_INVALID_URL",
            "network.proxy",
            "proxy host is missing",
        ));
    }
    Ok(())
}

pub fn validate_identifier(value: &str, path: &str) -> Result<(), ConfigError> {
    validate_non_empty(value, path)?;
    if value.len() > 64
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
    {
        return Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "invalid identifier",
        ));
    }
    Ok(())
}

pub fn validate_non_empty(value: &str, path: &str) -> Result<(), ConfigError> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(ConfigError::new(
            "CONFIG_INVALID_VALUE",
            path,
            "must be non-empty text",
        ));
    }
    Ok(())
}

fn dedupe_non_empty(values: Vec<String>, path: &str) -> Result<Vec<String>, ConfigError> {
    let mut deduped = Vec::new();
    for value in values {
        validate_non_empty(&value, path)?;
        let trimmed = value.trim().to_string();
        if !deduped.contains(&trimmed) {
            deduped.push(trimmed);
        }
    }
    Ok(deduped)
}

pub fn resolve_admin_token(config: &Config) -> Result<Option<String>, ConfigError> {
    if let Ok(value) = std::env::var(ENV_ADMIN_TOKEN_FILE) {
        if !value.trim().is_empty() {
            return resolve_required_secret(None, Some(Path::new(value.trim())))
                .map(Some)
                .map_err(|error| {
                    ConfigError::new("CONFIG_SECRET_ERROR", "server.admin_token_file", error)
                });
        }
    }
    if let Some(path) = &config.server.admin_token_file {
        return resolve_required_secret(None, Some(path))
            .map(Some)
            .map_err(|error| {
                ConfigError::new("CONFIG_SECRET_ERROR", "server.admin_token_file", error)
            });
    }
    if let (Some(service), Some(account)) = (
        config.server.admin_token_keyring_service.as_deref(),
        config.server.admin_token_keyring_account.as_deref(),
    ) {
        return resolve_keyring_secret(service, account)
            .map(Some)
            .map_err(|error| {
                ConfigError::new("CONFIG_SECRET_ERROR", "server.admin_token_keyring", error)
            });
    }
    let env_name = config.server.admin_token_env.as_deref();
    let fallback = env_name.unwrap_or(ENV_ADMIN_TOKEN);
    resolve_optional_secret(Some(fallback), None)
        .map_err(|error| ConfigError::new("CONFIG_SECRET_ERROR", "server.admin_token_env", error))
}

pub fn resolve_gateway_keys(config: &Config) -> Result<Vec<String>, ConfigError> {
    if let Ok(value) = std::env::var(ENV_GATEWAY_KEY_FILE) {
        if !value.trim().is_empty() {
            let secret =
                resolve_required_secret(None, Some(Path::new(value.trim()))).map_err(|error| {
                    ConfigError::new("CONFIG_SECRET_ERROR", "server.gateway_key_file", error)
                })?;
            return explicit_gateway_keys(&secret, "server.gateway_key_file");
        }
    }
    if let Some(path) = &config.server.gateway_key_file {
        let secret = resolve_required_secret(None, Some(path)).map_err(|error| {
            ConfigError::new("CONFIG_SECRET_ERROR", "server.gateway_key_file", error)
        })?;
        return explicit_gateway_keys(&secret, "server.gateway_key_file");
    }
    if let (Some(service), Some(account)) = (
        config.server.gateway_key_keyring_service.as_deref(),
        config.server.gateway_key_keyring_account.as_deref(),
    ) {
        let secret = resolve_keyring_secret(service, account).map_err(|error| {
            ConfigError::new("CONFIG_SECRET_ERROR", "server.gateway_key_keyring", error)
        })?;
        return explicit_gateway_keys(&secret, "server.gateway_key_keyring");
    }
    let explicit_env = config.server.gateway_key_env.is_some();
    let env_name = config
        .server
        .gateway_key_env
        .as_deref()
        .unwrap_or(ENV_GATEWAY_KEY);
    let secret = resolve_optional_secret(Some(env_name), None).map_err(|error| {
        ConfigError::new("CONFIG_SECRET_ERROR", "server.gateway_key_env", error)
    })?;
    match secret {
        Some(value) if explicit_env => explicit_gateway_keys(&value, "server.gateway_key_env"),
        Some(value) => Ok(split_keys(&value)),
        None => Ok(Vec::new()),
    }
}

fn explicit_gateway_keys(secret: &str, path: &str) -> Result<Vec<String>, ConfigError> {
    let keys = split_keys(secret);
    if keys.is_empty() {
        return Err(ConfigError::new(
            "CONFIG_SECRET_ERROR",
            path,
            "gateway key source produced no usable keys",
        ));
    }
    Ok(keys)
}

pub fn preflight_keyring_credentials(config: &Config) -> Result<(), ConfigError> {
    for upstream in &config.upstreams {
        preflight_auth_keyring(&upstream.auth, &format!("upstreams.{}.auth", upstream.id))?;
        for account in &upstream.accounts {
            preflight_auth_keyring(
                &account.auth,
                &format!("upstreams.{}.accounts.{}.auth", upstream.id, account.id),
            )?;
        }
    }
    Ok(())
}

fn preflight_auth_keyring(auth: &AuthConfig, path: &str) -> Result<(), ConfigError> {
    if let (Some(service), Some(account)) = (
        auth.keyring_service.as_deref(),
        auth.keyring_account.as_deref(),
    ) {
        resolve_keyring_secret(service, account).map_err(|error| {
            ConfigError::new("CONFIG_SECRET_ERROR", format!("{path}.keyring"), error)
        })?;
    }
    Ok(())
}

fn split_keys(value: &str) -> Vec<String> {
    value
        .split(['\n', ','])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(ToString::to_string)
        .collect()
}
