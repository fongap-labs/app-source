use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LEDGER_SCHEMA_VERSION: u32 = 1;
const MAX_STATE_FILE_BYTES: usize = 16 * 1024 * 1024;

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn ensure_private_dir(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn atomic_write(path: &Path, data: &[u8], private: bool) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let mut nonce = [0u8; 6];
    rand::thread_rng().fill_bytes(&mut nonce);
    let file_name = path
        .file_name()
        .and_then(|entry| entry.to_str())
        .unwrap_or("baton");
    let temp_path = path.with_file_name(format!(".{file_name}.tmp-{}", hex::encode(nonce)));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp_path)?;
    let write_result = (|| -> std::io::Result<()> {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        if private {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&temp_path, fs::Permissions::from_mode(0o600));
            }
        }
        fs::rename(&temp_path, path)?;
        if let Some(parent) = path.parent() {
            #[cfg(unix)]
            if let Ok(directory) = fs::File::open(parent) {
                let _ = directory.sync_all();
            }
            #[cfg(not(unix))]
            let _ = parent;
        }
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_result
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Totals {
    pub requests: u64,
    pub successes: u64,
    pub errors: u64,
    pub cancelled: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderStats {
    pub requests: u64,
    pub successes: u64,
    pub errors: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RequestLog {
    pub id: String,
    pub timestamp_ms: u64,
    pub kind: String,
    pub method: String,
    pub path: String,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub status: u16,
    pub duration_ms: u64,
    pub ttft_ms: Option<u64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub stream: bool,
    pub error_code: Option<String>,
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub account: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ledger {
    pub schema_version: u32,
    pub updated_at_ms: u64,
    pub totals: Totals,
    pub providers: BTreeMap<String, ProviderStats>,
    pub logs: Vec<RequestLog>,
}

impl Default for Ledger {
    fn default() -> Self {
        Self {
            schema_version: LEDGER_SCHEMA_VERSION,
            updated_at_ms: now_millis(),
            totals: Totals::default(),
            providers: BTreeMap::new(),
            logs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageSummary {
    pub totals: Totals,
    pub providers: BTreeMap<String, ProviderStats>,
    pub recent_logs: Vec<RequestLog>,
}

impl Ledger {
    pub fn record_request(&mut self, log: RequestLog, max_logs: usize) {
        self.record_request_with_meta(log, None, None, max_logs);
    }

    pub fn record_request_with_meta(
        &mut self,
        mut log: RequestLog,
        client: Option<String>,
        account: Option<String>,
        max_logs: usize,
    ) {
        log.client = client;
        log.account = account;
        self.totals.requests = self.totals.requests.saturating_add(1);
        if log.status >= 200 && log.status < 400 && log.error_code.is_none() {
            self.totals.successes = self.totals.successes.saturating_add(1);
        } else {
            self.totals.errors = self.totals.errors.saturating_add(1);
        }
        self.totals.input_tokens = self.totals.input_tokens.saturating_add(log.input_tokens);
        self.totals.output_tokens = self.totals.output_tokens.saturating_add(log.output_tokens);
        self.totals.duration_ms = self.totals.duration_ms.saturating_add(log.duration_ms);
        if let Some(provider) = &log.provider {
            let entry = self.providers.entry(provider.clone()).or_default();
            entry.requests = entry.requests.saturating_add(1);
            if log.status >= 200 && log.status < 400 && log.error_code.is_none() {
                entry.successes = entry.successes.saturating_add(1);
            } else {
                entry.errors = entry.errors.saturating_add(1);
            }
            entry.input_tokens = entry.input_tokens.saturating_add(log.input_tokens);
            entry.output_tokens = entry.output_tokens.saturating_add(log.output_tokens);
            entry.duration_ms = entry.duration_ms.saturating_add(log.duration_ms);
        }
        self.logs.push(sanitize_log(log));
        if self.logs.len() > max_logs {
            let remove = self.logs.len() - max_logs;
            self.logs.drain(0..remove);
        }
        self.updated_at_ms = now_millis();
    }

    pub fn record_cancelled(&mut self) {
        self.totals.cancelled = self.totals.cancelled.saturating_add(1);
    }

    pub fn summary(&self, max_logs: usize) -> UsageSummary {
        let skip = self.logs.len().saturating_sub(max_logs);
        UsageSummary {
            totals: self.totals.clone(),
            providers: self.providers.clone(),
            recent_logs: self.logs.iter().skip(skip).cloned().collect(),
        }
    }
}

fn sanitize_log(mut log: RequestLog) -> RequestLog {
    log.id = sanitize_short(&log.id, 64);
    log.kind = sanitize_short(&log.kind, 32);
    log.method = sanitize_short(&log.method, 16);
    log.path = sanitize_short(&log.path, 256);
    log.model = log.model.map(|value| sanitize_short(&value, 200));
    log.provider = log.provider.map(|value| sanitize_short(&value, 64));
    log.error_code = log.error_code.map(|value| sanitize_short(&value, 64));
    log.client = log.client.map(|value| sanitize_short(&value, 64));
    log.account = log.account.map(|value| sanitize_short(&value, 64));
    log
}

fn sanitize_short(value: &str, limit: usize) -> String {
    value
        .chars()
        .filter(|character| !character.is_control())
        .take(limit)
        .collect()
}

pub struct LedgerStore {
    path: PathBuf,
    backup_path: PathBuf,
}

impl LedgerStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("ledger.json"),
            backup_path: data_dir.join("ledger.backup.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<Ledger, String> {
        if !self.path.exists() {
            return Ok(Ledger::default());
        }
        let metadata = fs::metadata(&self.path).map_err(|error| error.to_string())?;
        if metadata.len() > MAX_STATE_FILE_BYTES as u64 {
            return Err("ledger file exceeds size limit".to_string());
        }
        let raw = fs::read_to_string(&self.path).map_err(|error| error.to_string())?;
        let value: serde_json::Value =
            serde_json::from_str(&raw).map_err(|error| error.to_string())?;
        let version = value
            .get("schema_version")
            .and_then(|entry| entry.as_u64())
            .unwrap_or(0);
        if version > LEDGER_SCHEMA_VERSION as u64 {
            return Err("ledger schema is newer than this binary".to_string());
        }
        if version < LEDGER_SCHEMA_VERSION as u64 {
            let snapshot = raw.as_bytes();
            atomic_write(&self.backup_path, snapshot, true).map_err(|error| error.to_string())?;
            let ledger = Ledger::default();
            return Ok(ledger);
        }
        serde_json::from_value::<Ledger>(value).map_err(|error| error.to_string())
    }

    pub fn save(&self, ledger: &Ledger) -> Result<(), String> {
        let mut copy = ledger.clone();
        copy.schema_version = LEDGER_SCHEMA_VERSION;
        let bytes = serde_json::to_vec(&copy).map_err(|error| error.to_string())?;
        atomic_write(&self.path, &bytes, true).map_err(|error| error.to_string())
    }

    pub fn recover_from_backup(&self, data_dir: &Path) -> Result<Option<Ledger>, String> {
        if !self.backup_path.exists() {
            return Ok(None);
        }
        let metadata = fs::metadata(&self.backup_path).map_err(|error| error.to_string())?;
        if metadata.len() > MAX_STATE_FILE_BYTES as u64 {
            return Ok(None);
        }
        let raw = fs::read_to_string(&self.backup_path).map_err(|error| error.to_string())?;
        let value: serde_json::Value =
            serde_json::from_str(&raw).map_err(|error| error.to_string())?;
        let ledger: Ledger = serde_json::from_value(value).map_err(|error| error.to_string())?;
        if self.path.exists() {
            let corrupt = data_dir.join(format!("ledger.corrupt-{}.json", now_millis()));
            let _ = fs::rename(&self.path, corrupt);
        }
        Ok(Some(ledger))
    }

    pub fn backup_path(&self) -> &Path {
        &self.backup_path
    }
}

pub fn save_config_atomic(path: &Path, raw_json: &[u8]) -> Result<(), String> {
    if path.exists() {
        let backup = path.with_extension("json.bak");
        let existing = fs::read(path).map_err(|error| error.to_string())?;
        if existing.len() <= MAX_STATE_FILE_BYTES {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&existing) {
                let legacy = value.get("schema_version").is_none();
                if !legacy {
                    atomic_write(&backup, &existing, true).map_err(|error| error.to_string())?;
                }
            }
        }
    }
    atomic_write(path, raw_json, true).map_err(|error| error.to_string())
}
