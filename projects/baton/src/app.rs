use crate::config::{
    Config, ENV_ALLOWED_HOSTS, ENV_CONFIG, ENV_GATEWAY_URL, ENV_HOST, ENV_PORT, LEGACY_ENV_CONFIG,
    preflight_keyring_credentials, resolve_admin_token, resolve_gateway_keys,
};
use crate::core::routing::RuntimeRouter;
use crate::core::subscription::SubscriptionManager;
use crate::forward::UpstreamTransport;
use crate::privacy::PrivacyEngine;
use crate::storage::{Ledger, LedgerStore, atomic_write, ensure_private_dir, now_millis};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tracing::warn;

const SESSION_TTL_SECS: u64 = 43_200;
const MAX_SESSIONS: usize = 128;
const MIN_SECRET_LENGTH: usize = 8;
const LOGIN_WINDOW_SECS: u64 = 300;
const LOGIN_MAX_FAILURES: usize = 10;
const LOGIN_BLOCK_SECS: u64 = 30;

#[derive(Debug, Clone)]
pub struct RequestId(pub String);

pub struct RuntimeState {
    pub config: Config,
    pub privacy: PrivacyEngine,
    pub privacy_warning: Option<String>,
    pub transport: Arc<UpstreamTransport>,
    pub concurrency: Arc<Semaphore>,
}

pub struct AppState {
    pub runtime: std::sync::RwLock<Arc<RuntimeState>>,
    pub config_path: Option<PathBuf>,
    pub configured: AtomicBool,
    pub router: Arc<RuntimeRouter>,
    pub subscriptions: Arc<SubscriptionManager>,
    pub ledger: Arc<Mutex<Ledger>>,
    pub ledger_store: LedgerStore,
    pub ledger_dirty: AtomicBool,
    pub admin_token: String,
    pub client_token: String,
    pub gateway_keys: Vec<String>,
    pub request_meta: Mutex<HashMap<String, (Option<String>, Option<String>)>>,
    pub sessions: Mutex<HashMap<String, Instant>>,
    pub login_guard: Mutex<LoginGuard>,
    pub config_guard: Mutex<u64>,
    pub listen_host: String,
    pub listen_port: u16,
    pub gateway_url: String,
    pub started: Instant,
    pub data_dir: PathBuf,
}

pub struct LoginGuard {
    failures: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

impl LoginGuard {
    fn new() -> Self {
        Self {
            failures: VecDeque::new(),
            blocked_until: None,
        }
    }

    pub fn is_blocked(&mut self, now: Instant) -> bool {
        if let Some(until) = self.blocked_until {
            if until > now {
                return true;
            }
            self.blocked_until = None;
        }
        false
    }

    pub fn record_failure(&mut self, now: Instant) {
        while self.failures.front().is_some_and(|entry| {
            now.saturating_duration_since(*entry) > Duration::from_secs(LOGIN_WINDOW_SECS)
        }) {
            self.failures.pop_front();
        }
        self.failures.push_back(now);
        if self.failures.len() >= LOGIN_MAX_FAILURES {
            self.blocked_until = Some(now + Duration::from_secs(LOGIN_BLOCK_SECS));
            self.failures.clear();
        }
    }

    pub fn record_success(&mut self) {
        self.failures.clear();
        self.blocked_until = None;
    }
}

impl AppState {
    pub fn load_and_build(
        config_path: Option<PathBuf>,
        host: String,
        port: u16,
    ) -> Result<Arc<Self>, String> {
        let configured = config_path.as_ref().is_some_and(|path| path.exists());
        let config = match &config_path {
            Some(path) if path.exists() => {
                Config::load_from_path(path).map_err(|error| error.to_string())?
            }
            _ => Config::default()
                .normalized()
                .map_err(|error| error.to_string())?,
        };
        Self::build(config, config_path, configured, host, port)
    }

    pub fn resolve_path(config_arg: Option<PathBuf>) -> Option<PathBuf> {
        if let Some(path) = config_arg {
            return Some(path);
        }
        for name in [ENV_CONFIG, LEGACY_ENV_CONFIG] {
            if let Ok(value) = std::env::var(name) {
                if !value.trim().is_empty() {
                    return Some(PathBuf::from(value.trim()));
                }
            }
        }
        Some(Config::default().data_dir().join("config.json"))
    }

    pub fn resolve_listen(
        config: &Config,
        host_arg: Option<String>,
        port_arg: Option<u16>,
    ) -> (String, u16) {
        let env_host = std::env::var(ENV_HOST)
            .ok()
            .filter(|value| !value.trim().is_empty());
        let host = host_arg
            .or(env_host)
            .unwrap_or_else(|| config.server.host.clone());
        let env_port = std::env::var(ENV_PORT)
            .ok()
            .and_then(|value| value.trim().parse::<u16>().ok());
        let port = port_arg.or(env_port).unwrap_or(config.server.port);
        (host, port)
    }

    pub fn build(
        mut config: Config,
        config_path: Option<PathBuf>,
        configured: bool,
        host: String,
        port: u16,
    ) -> Result<Arc<Self>, String> {
        if let Ok(value) = std::env::var(ENV_ALLOWED_HOSTS) {
            let hosts = value
                .split(',')
                .map(|entry| entry.trim().to_ascii_lowercase())
                .filter(|entry| !entry.is_empty())
                .collect::<Vec<_>>();
            if hosts.is_empty() {
                return Err("BATON_ALLOWED_HOSTS must not be empty".to_string());
            }
            if hosts.iter().any(|entry| {
                entry
                    .chars()
                    .any(|character| character.is_whitespace() || character == '/')
            }) {
                return Err("BATON_ALLOWED_HOSTS contains an invalid host".to_string());
            }
            config.server.allowed_hosts = hosts;
        }
        preflight_keyring_credentials(&config).map_err(|error| error.to_string())?;
        let data_dir = config.data_dir();
        ensure_private_dir(&data_dir)
            .map_err(|error| format!("unable to create data directory: {error}"))?;
        let ledger_store = LedgerStore::new(&data_dir);
        let ledger = match ledger_store.load() {
            Ok(ledger) => ledger,
            Err(error) => {
                warn!(%error, "ledger load failed");
                match ledger_store.recover_from_backup(&data_dir) {
                    Ok(Some(ledger)) => ledger,
                    _ => {
                        if ledger_store.path().exists() {
                            let corrupt =
                                data_dir.join(format!("ledger.corrupt-{}.json", now_millis()));
                            let _ = std::fs::rename(ledger_store.path(), corrupt);
                        }
                        Ledger::default()
                    }
                }
            }
        };
        let (privacy, privacy_warning) =
            PrivacyEngine::load(&config.privacy, config.limits.max_mask_entries);
        if let Some(warning) = &privacy_warning {
            warn!(%warning, "privacy rules fallback");
        }
        let transport = UpstreamTransport::build(&config)?;
        let loopback = is_loopback_host(&host);
        let admin_token = match resolve_admin_token(&config).map_err(|error| error.to_string())? {
            Some(token) => {
                validate_secret(&token, "admin token")?;
                token
            }
            None => {
                if !loopback {
                    return Err("admin token is required for a non-loopback listener".to_string());
                }
                let token = random_hex(32);
                let token_path = data_dir.join("admin.token");
                atomic_write(&token_path, token.as_bytes(), true)
                    .map_err(|error| format!("unable to persist admin token: {error}"))?;
                tracing::info!(path = %token_path.display(), "generated local admin token file");
                token
            }
        };
        let mut gateway_keys = resolve_gateway_keys(&config).map_err(|error| error.to_string())?;
        if !loopback && gateway_keys.is_empty() {
            return Err("gateway key is required for a non-loopback listener".to_string());
        }
        if gateway_keys.is_empty() {
            let key_path = data_dir.join("gateway.key");
            let existing = std::fs::read_to_string(&key_path).ok().map(|value| value.trim().to_string());
            let key = match existing {
                Some(value) if validate_secret(&value, "gateway key").is_ok() => value,
                _ => {
                    let generated = random_hex(32);
                    atomic_write(&key_path, generated.as_bytes(), true)
                        .map_err(|error| format!("unable to persist gateway key: {error}"))?;
                    generated
                }
            };
            gateway_keys.push(key);
        }
        for key in &gateway_keys {
            validate_secret(key, "gateway key")?;
        }
        let concurrency = Arc::new(Semaphore::new(config.limits.max_concurrent_requests));
        let gateway_url = std::env::var(ENV_GATEWAY_URL)
            .ok()
            .filter(|entry| !entry.trim().is_empty())
            .unwrap_or_else(|| format_gateway_url(&host, port));
        let runtime = Arc::new(RuntimeState {
            config,
            privacy,
            privacy_warning,
            transport: Arc::new(transport),
            concurrency,
        });
        Ok(Arc::new(Self {
            runtime: std::sync::RwLock::new(runtime),
            config_path,
            configured: AtomicBool::new(configured),
            router: Arc::new(RuntimeRouter::new()),
            subscriptions: SubscriptionManager::new(),
            ledger: Arc::new(Mutex::new(ledger)),
            ledger_store,
            ledger_dirty: AtomicBool::new(false),
            admin_token,
            client_token: random_hex(32),
            gateway_keys,
            request_meta: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            login_guard: Mutex::new(LoginGuard::new()),
            config_guard: Mutex::new(0),
            listen_host: host,
            listen_port: port,
            gateway_url,
            started: Instant::now(),
            data_dir,
        }))
    }

    pub fn validate_admin_token(&self, candidate: &str) -> bool {
        secure_eq(candidate, &self.admin_token)
    }

    pub fn validate_client_token(&self, candidate: &str) -> bool {
        secure_eq(candidate, &self.client_token)
    }

    pub fn validate_gateway_key(&self, candidate: &str) -> bool {
        self.gateway_keys
            .iter()
            .any(|key| secure_eq(candidate, key))
    }

    pub fn issue_session(&self) -> String {
        let token = random_hex(32);
        let now = Instant::now();
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        sessions.retain(|_, expires| *expires > now);
        if sessions.len() >= MAX_SESSIONS {
            if let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, expires)| **expires)
                .map(|(key, _)| key.clone())
            {
                sessions.remove(&oldest);
            }
        }
        sessions.insert(token.clone(), now + Duration::from_secs(SESSION_TTL_SECS));
        token
    }

    pub fn validate_session(&self, token: &str) -> bool {
        let now = Instant::now();
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let valid = sessions.get(token).is_some_and(|expires| *expires > now);
        if !valid {
            sessions.remove(token);
        }
        valid
    }

    pub fn revoke_session(&self, token: &str) {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        sessions.remove(token);
    }

    pub fn mark_dirty(&self) {
        self.ledger_dirty.store(true, Ordering::Release);
    }

    pub fn persist_ledger_if_dirty(&self) -> Result<(), String> {
        if !self.runtime().config.storage.persist_usage {
            return Ok(());
        }
        if !self.ledger_dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let snapshot = self
            .ledger
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        self.ledger_store.save(&snapshot)
    }

    pub fn flush_ledger(&self) {
        if self.runtime().config.storage.persist_usage {
            let snapshot = self
                .ledger
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            if let Err(error) = self.ledger_store.save(&snapshot) {
                warn!(%error, "ledger flush failed");
            }
        }
    }

    pub fn runtime(&self) -> Arc<RuntimeState> {
        Arc::clone(
            &*self
                .runtime
                .read()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }

    pub fn commit_runtime(&self, runtime: RuntimeState) {
        *self
            .runtime
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Arc::new(runtime);
    }

    pub fn max_request_bytes(&self) -> usize {
        self.runtime().config.limits.max_request_bytes
    }

    pub fn config_revision(&self) -> u64 {
        *self
            .config_guard
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl AppState {
    pub fn is_configured(&self) -> bool {
        self.configured.load(Ordering::Acquire)
    }
}

pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    trimmed
        .parse::<std::net::IpAddr>()
        .map(|address| address.is_loopback())
        .unwrap_or(false)
}

pub fn format_gateway_url(host: &str, port: u16) -> String {
    let display_host = if is_loopback_host(host) || matches!(host.trim(), "0.0.0.0" | "::") {
        "127.0.0.1"
    } else {
        host.trim().trim_start_matches('[').trim_end_matches(']')
    };
    if display_host.contains(':') {
        format!("http://[{display_host}]:{port}")
    } else {
        format!("http://{display_host}:{port}")
    }
}

fn validate_secret(secret: &str, label: &str) -> Result<(), String> {
    if secret.len() < MIN_SECRET_LENGTH {
        return Err(format!("{label} is too short"));
    }
    if secret.chars().any(|character| character.is_control()) {
        return Err(format!("{label} contains control characters"));
    }
    Ok(())
}

pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buffer);
    hex::encode(buffer)
}

pub fn secure_eq(left: &str, right: &str) -> bool {
    let left_hash = Sha256::digest(left.as_bytes());
    let right_hash = Sha256::digest(right.as_bytes());
    left_hash
        .iter()
        .zip(right_hash.iter())
        .fold(0u8, |accumulator, (a, b)| accumulator | (a ^ b))
        == 0
}
