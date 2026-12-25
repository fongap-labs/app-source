use crate::config::APP_VERSION;
use base64::{Engine as _, engine::general_purpose};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MANIFEST_SCHEMA_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4096;
const MAX_ARTIFACT_BYTES: u64 = 512 * 1024 * 1024;
const FETCH_TIMEOUT_SECS: u64 = 30;
const UPDATE_PUBLIC_KEY: Option<&str> = option_env!("BATON_UPDATE_PUBKEY");
const UPDATE_URL_PREFIX: Option<&str> = option_env!("BATON_UPDATE_URL_PREFIX");
const ENV_UPDATE_STATE_FILE: &str = "BATON_UPDATE_STATE_FILE";
const ENV_DATA_DIR: &str = "BATON_DATA_DIR";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdateManifest {
    pub schema_version: u32,
    pub version: String,
    pub artifacts: BTreeMap<String, UpdateArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpdateArtifact {
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatePlan {
    pub current: String,
    pub version: String,
    pub artifact: UpdateArtifact,
}

pub fn platform_key() -> Result<String, String> {
    let os = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        "linux" => "linux",
        other => return Err(format!("unsupported update platform: {other}")),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => return Err(format!("unsupported update architecture: {other}")),
    };
    Ok(format!("{os}-{arch}"))
}

fn parse_version(value: &str) -> Result<(u64, u64, u64), String> {
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() != 3 {
        return Err("version must use major.minor.patch".to_string());
    }
    let mut parsed = [0u64; 3];
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("version must contain numeric components".to_string());
        }
        parsed[index] = part
            .parse::<u64>()
            .map_err(|_| "version component is out of range".to_string())?;
    }
    Ok((parsed[0], parsed[1], parsed[2]))
}

fn validate_sha256(value: &str) -> Result<String, String> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("artifact sha256 must be 64 hexadecimal characters".to_string());
    }
    Ok(value.to_ascii_lowercase())
}

pub fn parse_manifest(text: &str) -> Result<UpdateManifest, String> {
    let manifest: UpdateManifest =
        serde_json::from_str(text).map_err(|_| "invalid update manifest JSON".to_string())?;
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err("unsupported update manifest schema".to_string());
    }
    parse_version(&manifest.version)?;
    if manifest.artifacts.is_empty() {
        return Err("update manifest has no artifacts".to_string());
    }
    let mut normalized = BTreeMap::new();
    for (platform, artifact) in manifest.artifacts {
        if platform.is_empty()
            || platform.len() > 64
            || !platform
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("invalid update artifact platform key".to_string());
        }
        let is_http = artifact.url.starts_with("http://") || artifact.url.starts_with("https://");
        if artifact.url.is_empty() || artifact.url.len() > 2048 {
            return Err("invalid update artifact url".to_string());
        }
        let invalid_url =
            |character: char| character.is_control() || (is_http && character.is_whitespace());
        if artifact.url.chars().any(invalid_url) {
            return Err("invalid update artifact url".to_string());
        }
        let sha256 = validate_sha256(&artifact.sha256)?;
        normalized.insert(
            platform,
            UpdateArtifact {
                url: artifact.url,
                sha256,
            },
        );
    }
    Ok(UpdateManifest {
        schema_version: manifest.schema_version,
        version: manifest.version,
        artifacts: normalized,
    })
}

pub fn select_update(
    manifest: &UpdateManifest,
    platform: &str,
    current_version: &str,
) -> Result<Option<UpdatePlan>, String> {
    let current = parse_version(current_version)?;
    let latest = parse_version(&manifest.version)?;
    let artifact = manifest
        .artifacts
        .get(platform)
        .cloned()
        .ok_or_else(|| format!("update manifest has no artifact for {platform}"))?;
    if latest > current {
        Ok(Some(UpdatePlan {
            current: current_version.to_string(),
            version: manifest.version.clone(),
            artifact,
        }))
    } else {
        Ok(None)
    }
}

fn is_http_source(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .build()
        .map_err(|_| "unable to build update HTTP client".to_string())
}

async fn load_manifest_bytes(source: &str) -> Result<Vec<u8>, String> {
    if is_http_source(source) {
        let response = http_client()?
            .get(source)
            .send()
            .await
            .map_err(|_| "unable to fetch update manifest".to_string())?;
        if !response.status().is_success() {
            return Err("update manifest request failed".to_string());
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_MANIFEST_BYTES as u64)
        {
            return Err("update manifest is too large".to_string());
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| "unable to read update manifest".to_string())?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err("update manifest is too large".to_string());
        }
        Ok(bytes.to_vec())
    } else {
        let bytes = fs::read(source).map_err(|_| "unable to read update manifest".to_string())?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err("update manifest is too large".to_string());
        }
        Ok(bytes)
    }
}

fn parse_update_pubkey(raw: &str) -> Result<minisign_verify::PublicKey, String> {
    let trimmed = raw.trim();
    if let Ok(key) = minisign_verify::PublicKey::from_base64(trimmed) {
        return Ok(key);
    }
    if let Ok(key) = minisign_verify::PublicKey::decode(trimmed) {
        return Ok(key);
    }
    let cleaned: String = trimmed
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let bytes = general_purpose::STANDARD
        .decode(&cleaned)
        .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(&cleaned))
        .map_err(|_| "invalid update public key encoding".to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "invalid update public key".to_string())?;
    minisign_verify::PublicKey::decode(text.trim())
        .map_err(|_| "invalid update public key".to_string())
}

pub fn verify_manifest_signature(
    pubkey_b64: &str,
    manifest_bytes: &[u8],
    signature_text: &str,
) -> Result<(), String> {
    if pubkey_b64.trim().is_empty() {
        return Err("update signing public key is not configured".to_string());
    }
    let key = parse_update_pubkey(pubkey_b64)?;
    let signature = minisign_verify::Signature::decode(signature_text)
        .map_err(|_| "invalid update manifest signature".to_string())?;
    match key.verify(manifest_bytes, &signature, false) {
        Ok(()) => Ok(()),
        Err(minisign_verify::Error::UnexpectedAlgorithm) => key
            .verify(manifest_bytes, &signature, true)
            .map_err(|_| "update manifest signature verification failed".to_string()),
        Err(_) => Err("update manifest signature verification failed".to_string()),
    }
}

async fn fetch_signature_text(source: &str) -> Result<String, String> {
    let signature_url = format!("{source}.minisig");
    let response = http_client()?
        .get(signature_url)
        .send()
        .await
        .map_err(|_| "unable to fetch update manifest signature".to_string())?;
    if !response.status().is_success() {
        return Err("update manifest signature request failed".to_string());
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_SIGNATURE_BYTES as u64)
    {
        return Err("update manifest signature is too large".to_string());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "unable to read update manifest signature".to_string())?;
    if bytes.len() > MAX_SIGNATURE_BYTES {
        return Err("update manifest signature is too large".to_string());
    }
    String::from_utf8(bytes.to_vec())
        .map_err(|_| "update manifest signature is not UTF-8".to_string())
}

pub fn validate_artifact_urls(manifest: &UpdateManifest, prefix: &str) -> Result<(), String> {
    if prefix.trim().is_empty() {
        return Err("update artifact url prefix is not configured".to_string());
    }
    if manifest
        .artifacts
        .values()
        .any(|artifact| !artifact.url.starts_with(prefix))
    {
        return Err("update artifact url is outside the allowed release path".to_string());
    }
    Ok(())
}

pub async fn fetch_manifest(source: &str) -> Result<UpdateManifest, String> {
    let remote = is_http_source(source);
    let public_key = UPDATE_PUBLIC_KEY.unwrap_or("");
    let prefix = UPDATE_URL_PREFIX.unwrap_or("");
    if remote {
        if public_key.trim().is_empty() {
            return Err("remote updates require a built-in update signing public key".to_string());
        }
        if prefix.trim().is_empty() {
            return Err("remote updates require a built-in artifact url prefix".to_string());
        }
    }
    let bytes = load_manifest_bytes(source).await?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| "update manifest is not UTF-8".to_string())?;
    let manifest = parse_manifest(text)?;
    if remote {
        let signature = fetch_signature_text(source).await?;
        verify_manifest_signature(public_key, &bytes, &signature)?;
        validate_artifact_urls(&manifest, prefix)?;
    }
    Ok(manifest)
}

pub fn evaluate_rollback(seen: Option<&str>, candidate: &str) -> Result<String, String> {
    let candidate_version = parse_version(candidate)?;
    let seen_version = match seen {
        Some(value) => Some(parse_version(value)?),
        None => None,
    };
    if let Some(seen_version) = seen_version {
        if candidate_version < seen_version {
            return Err(
                "update manifest is older than a previously seen version (rollback rejected)"
                    .to_string(),
            );
        }
    }
    let record = match (seen, seen_version) {
        (Some(seen), Some(seen_version)) if seen_version >= candidate_version => seen.to_string(),
        _ => candidate.to_string(),
    };
    Ok(record)
}

fn update_state_path() -> PathBuf {
    if let Ok(value) = std::env::var(ENV_UPDATE_STATE_FILE) {
        if !value.trim().is_empty() {
            return PathBuf::from(value.trim());
        }
    }
    if let Ok(value) = std::env::var(ENV_DATA_DIR) {
        if !value.trim().is_empty() {
            return PathBuf::from(value.trim()).join("update-state.json");
        }
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .or_else(|| std::env::var_os("HOME"))
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Baton").join("update-state.json")
}

pub fn guard_against_rollback(version: &str) -> Result<(), String> {
    guard_against_rollback_at(version, &update_state_path())
}

pub fn guard_against_rollback_at(version: &str, path: &Path) -> Result<(), String> {
    let seen = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| {
            value
                .get("highest_version")
                .and_then(|entry| entry.as_str())
                .map(ToString::to_string)
        });
    let record = evaluate_rollback(seen.as_deref(), version)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|_| "unable to create update state directory".to_string())?;
    }
    let temporary = path.with_file_name(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("update-state.json"),
        std::process::id()
    ));
    let body = serde_json::json!({ "highest_version": record }).to_string();
    {
        let mut file =
            File::create(&temporary).map_err(|_| "unable to write update state".to_string())?;
        file.write_all(body.as_bytes())
            .map_err(|_| "unable to write update state".to_string())?;
        file.sync_all()
            .map_err(|_| "unable to flush update state".to_string())?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&temporary, path).map_err(|_| "unable to persist update state".to_string())
}

fn partial_path(destination: &Path) -> Result<PathBuf, String> {
    let name = destination
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "update output path has no file name".to_string())?;
    Ok(destination.with_file_name(format!(".{name}.{}.part", std::process::id())))
}

fn write_hashed_chunk(
    temp: &mut File,
    hasher: &mut Sha256,
    chunk: &[u8],
    total: &mut u64,
) -> Result<(), String> {
    *total = total
        .checked_add(chunk.len() as u64)
        .ok_or_else(|| "update artifact is too large".to_string())?;
    if *total > MAX_ARTIFACT_BYTES {
        return Err("update artifact is too large".to_string());
    }
    temp.write_all(chunk)
        .map_err(|_| "unable to write update artifact".to_string())?;
    hasher.update(chunk);
    Ok(())
}

async fn download_http_artifact(
    source: &str,
    temp: &mut File,
    hasher: &mut Sha256,
) -> Result<u64, String> {
    let response = http_client()?
        .get(source)
        .send()
        .await
        .map_err(|_| "unable to download update artifact".to_string())?;
    if !response.status().is_success() {
        return Err("update artifact request failed".to_string());
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_ARTIFACT_BYTES)
    {
        return Err("update artifact is too large".to_string());
    }
    let mut stream = response.bytes_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| "unable to read update artifact".to_string())?;
        write_hashed_chunk(temp, hasher, &chunk, &mut total)?;
    }
    Ok(total)
}

fn copy_local_artifact(source: &Path, temp: &mut File, hasher: &mut Sha256) -> Result<u64, String> {
    let mut input = File::open(source).map_err(|_| "unable to open update artifact".to_string())?;
    let metadata = input
        .metadata()
        .map_err(|_| "unable to inspect update artifact".to_string())?;
    if metadata.len() > MAX_ARTIFACT_BYTES {
        return Err("update artifact is too large".to_string());
    }
    let mut buffer = [0u8; 8192];
    let mut total = 0u64;
    loop {
        let read = input
            .read(&mut buffer)
            .map_err(|_| "unable to read update artifact".to_string())?;
        if read == 0 {
            break;
        }
        write_hashed_chunk(temp, hasher, &buffer[..read], &mut total)?;
    }
    Ok(total)
}

pub async fn fetch_artifact(source: &str, sha256: &str, destination: &Path) -> Result<u64, String> {
    let expected = validate_sha256(sha256)?;
    if destination.exists() {
        return Err("update output path already exists".to_string());
    }
    if let Some(parent) = destination.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|_| "unable to create update output directory".to_string())?;
        }
    }
    let temp_path = partial_path(destination)?;
    let mut temp = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp_path)
        .map_err(|_| "unable to create update staging file".to_string())?;
    let mut hasher = Sha256::new();
    let result = if is_http_source(source) {
        download_http_artifact(source, &mut temp, &mut hasher).await
    } else {
        copy_local_artifact(Path::new(source), &mut temp, &mut hasher)
    };
    let bytes = match result {
        Ok(bytes) => bytes,
        Err(error) => {
            drop(temp);
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
    };
    if temp.sync_all().is_err() {
        drop(temp);
        let _ = fs::remove_file(&temp_path);
        return Err("unable to flush update staging file".to_string());
    }
    drop(temp);
    let actual = hex::encode(hasher.finalize());
    if actual != expected {
        let _ = fs::remove_file(&temp_path);
        return Err("UPDATE_CHECKSUM_MISMATCH".to_string());
    }
    if fs::rename(&temp_path, destination).is_err() {
        let _ = fs::remove_file(&temp_path);
        return Err("unable to finalize update artifact".to_string());
    }
    Ok(bytes)
}

fn update_help() {
    println!(
        "Baton {APP_VERSION} updater\n\nUsage: baton update check --manifest <path|url> [--output <file>]\n       baton update apply --manifest <path|url> [--install-dir <dir>]\n\nOptions:\n  --manifest <source>  Update manifest JSON file or HTTPS URL (remote manifests require a Minisign signature)\n  --output <file>      Download and SHA-256 verify the matching artifact without overwriting the running binary\n  --install-dir <dir>  Installation directory for update apply (default: inferred from installed binary)\n  --help               Print update command help"
    );
}

fn parse_update_args(args: &[String]) -> Result<(String, Option<PathBuf>), String> {
    if args.first().map(String::as_str) != Some("check") {
        return Err(
            "usage: baton update check --manifest <path|url> [--output <file>]".to_string(),
        );
    }
    let mut manifest: Option<String> = None;
    let mut output: Option<PathBuf> = None;
    let mut index = 1usize;
    while index < args.len() {
        match args[index].as_str() {
            "--manifest" => {
                index += 1;
                let value = args
                    .get(index)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| "missing value for --manifest".to_string())?;
                manifest = Some(value.clone());
            }
            "--output" => {
                index += 1;
                let value = args
                    .get(index)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| "missing value for --output".to_string())?;
                output = Some(PathBuf::from(value));
            }
            other => return Err(format!("unknown update argument: {other}")),
        }
        index += 1;
    }
    let manifest = manifest.ok_or_else(|| "missing --manifest".to_string())?;
    Ok((manifest, output))
}

pub async fn run_cli(args: &[String]) -> Result<(), String> {
    if args
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        update_help();
        return Ok(());
    }
    let (manifest_source, output) = parse_update_args(args)?;
    let manifest = fetch_manifest(&manifest_source).await?;
    guard_against_rollback(&manifest.version)?;
    let platform = platform_key()?;
    let plan = select_update(&manifest, &platform, APP_VERSION)?;
    let Some(plan) = plan else {
        println!(
            "{}",
            serde_json::json!({
                "status": "up-to-date",
                "current": APP_VERSION,
                "latest": manifest.version,
            })
        );
        return Ok(());
    };
    let Some(output_path) = output else {
        println!(
            "{}",
            serde_json::json!({
                "status": "update-available",
                "current": plan.current,
                "latest": plan.version,
                "platform": platform,
                "sha256": plan.artifact.sha256,
            })
        );
        return Ok(());
    };
    let bytes = fetch_artifact(&plan.artifact.url, &plan.artifact.sha256, &output_path).await?;
    println!(
        "{}",
        serde_json::json!({
            "status": "downloaded",
            "current": plan.current,
            "latest": plan.version,
            "platform": platform,
            "sha256": plan.artifact.sha256,
            "bytes": bytes,
            "output": output_path.display().to_string(),
        })
    );
    Ok(())
}
