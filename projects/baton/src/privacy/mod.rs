use crate::config::{CustomPrivacyRule, PrivacyConfig, PrivacyMode};
use rand::RngCore;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

const EMBEDDED_RULES: &str = include_str!("../../rules/privacy.json");
const MAX_RULE_PATTERNS: usize = 64;
const MAX_PATTERN_LENGTH: usize = 4096;
const PLACEHOLDER_START: &str = "{{BATON_";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaskError {
    Capacity,
    InvalidInput,
}

impl fmt::Display for MaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capacity => formatter.write_str("masker capacity exceeded"),
            Self::InvalidInput => formatter.write_str("masker input is invalid"),
        }
    }
}

impl std::error::Error for MaskError {}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesFile {
    schema_version: u32,
    version: String,
    rules: Vec<RuleDefinition>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDefinition {
    kind: String,
    pattern: String,
}

#[derive(Clone)]
struct CompiledRule {
    kind: String,
    regex: Regex,
}

#[derive(Clone)]
pub struct PrivacyEngine {
    rules: Vec<CompiledRule>,
    version: String,
    max_entries: usize,
    mask_tool_arguments: bool,
}

impl PrivacyEngine {
    pub fn load(config: &PrivacyConfig, max_entries: usize) -> (Self, Option<String>) {
        if !config.enabled || config.mode == PrivacyMode::Off {
            return (
                Self {
                    rules: Vec::new(),
                    version: "off".to_string(),
                    max_entries,
                    mask_tool_arguments: config.mask_tool_arguments,
                },
                None,
            );
        }
        let (mut engine, warning) = if let Some(path) = &config.external_rules_file {
            match load_rules_file(path) {
                Ok(engine) => (engine, None),
                Err(error) => {
                    let (baseline, _) = baseline(max_entries);
                    (baseline, Some(format!("external privacy rules rejected: {error}")))
                }
            }
        } else {
            let path = std::env::var(crate::config::ENV_PRIVACY_RULES).ok();
            if let Some(path) = path.filter(|value| !value.trim().is_empty()) {
                match load_rules_file(Path::new(path.trim())) {
                    Ok(engine) => (engine, None),
                    Err(error) => {
                        let (baseline, _) = baseline(max_entries);
                        (baseline, Some(format!("external privacy rules rejected: {error}")))
                    }
                }
            } else {
                baseline(max_entries)
            }
        };
        engine.mask_tool_arguments = config.mask_tool_arguments;
        if config.mode == PrivacyMode::Custom && !config.custom_rules.is_empty() {
            match compile_custom_rules(&config.custom_rules, engine.version.clone()) {
                Ok(extra) => {
                    for rule in extra.rules {
                        if engine.rules.len() < MAX_RULE_PATTERNS {
                            engine.rules.push(rule);
                        }
                    }
                    engine.version.push_str("+custom");
                }
                Err(error) => {
                    return (
                        engine.with_max_entries(max_entries),
                        Some(format!("custom privacy rules rejected: {error}; using baseline")),
                    );
                }
            }
        }
        (engine.with_max_entries(max_entries), warning)
    }

    pub fn baseline(max_entries: usize) -> (Self, Option<String>) {
        baseline(max_entries)
    }

    pub fn mask_tool_arguments(&self) -> bool {
        self.mask_tool_arguments
    }

    fn with_max_entries(mut self, max_entries: usize) -> Self {
        self.max_entries = max_entries;
        self
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    pub fn masker(&self) -> Masker {
        Masker::new(self.clone())
    }
}

fn baseline(max_entries: usize) -> (PrivacyEngine, Option<String>) {
    let parsed: RulesFile =
        serde_json::from_str(EMBEDDED_RULES).expect("embedded privacy rules must parse");
    let engine = compile_rules(parsed)
        .expect("embedded privacy rules must compile")
        .with_max_entries(max_entries);
    (engine, None)
}

fn load_rules_file(path: &Path) -> Result<PrivacyEngine, String> {
    let raw = fs::read_to_string(path).map_err(|error| error.to_string())?;
    if raw.len() > 1_048_576 {
        return Err("rules file exceeds size limit".to_string());
    }
    let parsed: RulesFile = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
    compile_rules(parsed)
}

fn compile_rules(file: RulesFile) -> Result<PrivacyEngine, String> {
    if file.schema_version != 1 {
        return Err("unsupported schema version".to_string());
    }
    if file.version.trim().is_empty() || file.version.len() > 64 {
        return Err("invalid rules version".to_string());
    }
    if file.rules.is_empty() || file.rules.len() > MAX_RULE_PATTERNS {
        return Err("invalid rule count".to_string());
    }
    let mut rules = Vec::with_capacity(file.rules.len());
    for rule in file.rules {
        if rule.kind.is_empty()
            || rule.kind.len() > 64
            || !rule.kind.chars().all(|character| {
                character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
            })
        {
            return Err("invalid rule kind".to_string());
        }
        if rule.pattern.is_empty() || rule.pattern.len() > MAX_PATTERN_LENGTH {
            return Err("invalid rule pattern length".to_string());
        }
        let regex = Regex::new(&rule.pattern).map_err(|_| "invalid rule pattern".to_string())?;
        if regex.capture_names().flatten().all(|name| name != "secret") {
            return Err("rule must declare a secret capture group".to_string());
        }
        rules.push(CompiledRule {
            kind: rule.kind,
            regex,
        });
    }
    Ok(PrivacyEngine {
        rules,
        version: file.version,
        max_entries: 1024,
        mask_tool_arguments: true,
    })
}

fn compile_custom_rules(
    rules: &[CustomPrivacyRule],
    version: String,
) -> Result<PrivacyEngine, String> {
    if rules.len() > MAX_RULE_PATTERNS {
        return Err("too many custom rules".to_string());
    }
    let mut compiled = Vec::with_capacity(rules.len());
    for rule in rules {
        if rule.kind.is_empty()
            || rule.kind.len() > 64
            || !rule.kind.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        {
            return Err("invalid custom rule kind".to_string());
        }
        if rule.pattern.is_empty() || rule.pattern.len() > MAX_PATTERN_LENGTH {
            return Err("invalid custom rule pattern length".to_string());
        }
        let regex = Regex::new(&rule.pattern).map_err(|_| "invalid custom rule pattern".to_string())?;
        if regex.capture_names().flatten().all(|name| name != "secret") {
            return Err("custom rule must declare a secret capture group".to_string());
        }
        compiled.push(CompiledRule {
            kind: rule.kind.clone(),
            regex,
        });
    }
    Ok(PrivacyEngine {
        rules: compiled,
        version,
        max_entries: 1024,
        mask_tool_arguments: true,
    })
}

pub struct Masker {
    engine: PrivacyEngine,
    nonce: String,
    value_to_placeholder: HashMap<String, String>,
    placeholder_to_value: HashMap<String, String>,
    stats: BTreeMap<String, u64>,
    sequence: u64,
}

impl Masker {
    fn new(engine: PrivacyEngine) -> Self {
        let mut bytes = [0u8; 4];
        rand::thread_rng().fill_bytes(&mut bytes);
        Self {
            engine,
            nonce: hex::encode(bytes),
            value_to_placeholder: HashMap::new(),
            placeholder_to_value: HashMap::new(),
            stats: BTreeMap::new(),
            sequence: 0,
        }
    }

    pub fn mask_text(&mut self, text: &str) -> Result<String, MaskError> {
        let mut masked = text.to_string();
        for rule in self.engine.rules.clone() {
            let kind = rule.kind.clone();
            let nonce = self.nonce.clone();
            let mut error = None;
            let replaced = rule
                .regex
                .replace_all(&masked, |captures: &regex::Captures<'_>| {
                    if error.is_some() {
                        return captures[0].to_string();
                    }
                    let Some(secret) = captures.name("secret").map(|entry| entry.as_str()) else {
                        return captures[0].to_string();
                    };
                    if secret.is_empty() {
                        return captures[0].to_string();
                    }
                    let placeholder = match placeholder_for(
                        &mut self.value_to_placeholder,
                        &mut self.placeholder_to_value,
                        &mut self.stats,
                        &mut self.sequence,
                        &nonce,
                        self.engine.max_entries,
                        &kind,
                        secret,
                    ) {
                        Ok(value) => value,
                        Err(error_value) => {
                            error = Some(error_value);
                            return captures[0].to_string();
                        }
                    };
                    let prefix = captures
                        .name("prefix")
                        .map(|entry| entry.as_str())
                        .unwrap_or("");
                    format!("{prefix}{placeholder}")
                });
            if let Some(error_value) = error {
                return Err(error_value);
            }
            masked = replaced.into_owned();
        }
        Ok(masked)
    }

    pub fn mask_json(&mut self, value: &mut Value) -> Result<(), MaskError> {
        match value {
            Value::String(text) => {
                *text = self.mask_text(text)?;
            }
            Value::Array(items) => {
                for item in items {
                    self.mask_json(item)?;
                }
            }
            Value::Object(map) => {
                for (key, entry) in map.iter_mut() {
                    if key == "model" {
                        continue;
                    }
                    if !self.engine.mask_tool_arguments
                        && matches!(key.as_str(), "tool_calls" | "arguments" | "function_call")
                    {
                        continue;
                    }
                    self.mask_json(entry)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn unmask_text(&self, text: &str) -> String {
        if self.placeholder_to_value.is_empty() {
            return text.to_string();
        }
        let regex = placeholder_regex();
        regex
            .replace_all(text, |captures: &regex::Captures<'_>| {
                let placeholder = &captures[0];
                self.placeholder_to_value
                    .get(placeholder)
                    .cloned()
                    .unwrap_or_else(|| placeholder.to_string())
            })
            .into_owned()
    }

    pub fn unmask_json(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                *text = self.unmask_text(text);
            }
            Value::Array(items) => {
                for item in items {
                    self.unmask_json(item);
                }
            }
            Value::Object(map) => {
                for entry in map.values_mut() {
                    self.unmask_json(entry);
                }
            }
            _ => {}
        }
    }

    pub fn stats(&self) -> BTreeMap<String, u64> {
        self.stats.clone()
    }

    pub fn len(&self) -> usize {
        self.value_to_placeholder.len()
    }

    pub fn is_empty(&self) -> bool {
        self.value_to_placeholder.is_empty()
    }

    pub fn version(&self) -> &str {
        self.engine.version()
    }
}

fn placeholder_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"\{\{BATON_[A-Z0-9_]+_[0-9a-f]{8}_[0-9]+\}\}").expect("placeholder pattern")
    })
}

#[allow(clippy::too_many_arguments)]
fn placeholder_for(
    value_to_placeholder: &mut HashMap<String, String>,
    placeholder_to_value: &mut HashMap<String, String>,
    stats: &mut BTreeMap<String, u64>,
    sequence: &mut u64,
    nonce: &str,
    max_entries: usize,
    kind: &str,
    secret: &str,
) -> Result<String, MaskError> {
    if let Some(existing) = value_to_placeholder.get(secret) {
        return Ok(existing.clone());
    }
    if value_to_placeholder.len() >= max_entries {
        return Err(MaskError::Capacity);
    }
    *sequence += 1;
    let placeholder = format!("{{{{BATON_{kind}_{nonce}_{sequence}}}}}");
    value_to_placeholder.insert(secret.to_string(), placeholder.clone());
    placeholder_to_value.insert(placeholder.clone(), secret.to_string());
    *stats.entry(kind.to_string()).or_insert(0) += 1;
    Ok(placeholder)
}

pub struct StreamUnmasker {
    masker: Masker,
    pending: HashMap<String, String>,
}

impl StreamUnmasker {
    pub fn new(masker: Masker) -> Self {
        Self {
            masker,
            pending: HashMap::new(),
        }
    }

    pub fn unmask_json_event(&mut self, value: &mut Value) {
        let mut path = String::new();
        self.visit(value, &mut path);
    }

    fn visit(&mut self, value: &mut Value, path: &mut String) {
        match value {
            Value::String(text) => {
                let key = path.clone();
                let combined = match self.pending.remove(&key) {
                    Some(mut previous) => {
                        previous.push_str(text);
                        previous
                    }
                    None => text.clone(),
                };
                let (resolved, pending) = unmask_with_tail(&self.masker, &combined);
                if let Some(tail) = pending {
                    self.pending.insert(key, tail);
                }
                *text = resolved;
            }
            Value::Array(items) => {
                for (index, item) in items.iter_mut().enumerate() {
                    let length = path.len();
                    path.push('/');
                    path.push_str(&index.to_string());
                    self.visit(item, path);
                    path.truncate(length);
                }
            }
            Value::Object(map) => {
                for (key, entry) in map.iter_mut() {
                    let length = path.len();
                    path.push('/');
                    path.push_str(key);
                    self.visit(entry, path);
                    path.truncate(length);
                }
            }
            _ => {}
        }
    }

    pub fn flush_pending(&mut self) -> HashMap<String, String> {
        std::mem::take(&mut self.pending)
    }
}

fn unmask_with_tail(masker: &Masker, input: &str) -> (String, Option<String>) {
    let mut output = String::new();
    let mut index = 0;
    while index < input.len() {
        let rest = &input[index..];
        if rest.starts_with("{{BATON_") {
            if let Some(relative) = rest.find("}}") {
                let end = index + relative + 2;
                let candidate = &input[index..end];
                if is_complete_placeholder(candidate) {
                    output.push_str(&masker.unmask_text(candidate));
                    index = end;
                    continue;
                }
            } else if is_partial_placeholder(rest) {
                return (output, Some(rest.to_string()));
            }
        } else if rest.starts_with('{') && PLACEHOLDER_START.starts_with(rest) {
            return (output, Some(rest.to_string()));
        }
        let Some(character) = rest.chars().next() else {
            break;
        };
        output.push(character);
        index += character.len_utf8();
    }
    (output, None)
}

fn is_complete_placeholder(value: &str) -> bool {
    let Some(inner) = value
        .strip_prefix("{{BATON_")
        .and_then(|value| value.strip_suffix("}}"))
    else {
        return false;
    };
    let Some((kind_nonce, sequence)) = inner.rsplit_once('_') else {
        return false;
    };
    let Some((kind, nonce)) = kind_nonce.rsplit_once('_') else {
        return false;
    };
    if kind.is_empty()
        || nonce.len() != 8
        || !nonce.chars().all(|character| character.is_ascii_hexdigit())
    {
        return false;
    }
    if !kind.chars().all(|character| {
        character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
    }) {
        return false;
    }
    !sequence.is_empty() && sequence.chars().all(|character| character.is_ascii_digit())
}

fn is_partial_placeholder(value: &str) -> bool {
    let Some(rest) = value.strip_prefix(PLACEHOLDER_START) else {
        return false;
    };
    value.len() <= 128
        && !value.contains('}')
        && rest
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

pub fn mask_preview(
    engine: &PrivacyEngine,
    text: &str,
) -> Result<(String, BTreeMap<String, u64>), MaskError> {
    let mut masker = engine.masker();
    let masked = masker.mask_text(text)?;
    Ok((masked, masker.stats()))
}

pub fn validate_external_rules_file(path: &Path) -> Result<String, String> {
    let engine = load_rules_file(path)?;
    Ok(engine.version)
}
