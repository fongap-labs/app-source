use crate::config::APP_VERSION;
use crate::update::{
    fetch_artifact, fetch_manifest, guard_against_rollback_at, platform_key, select_update,
};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_BINARY_BYTES: u64 = 128 * 1024 * 1024;
const MAX_VERSION_BYTES: u64 = 64;
const MANIFEST_NAME: &str = ".baton-install.json";
const JOURNAL_NAME: &str = ".baton-update-journal.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    UpToDate {
        current: String,
        latest: String,
    },
    Replaced {
        current: String,
        version: String,
        binary_path: PathBuf,
    },
}

struct InstallState {
    manifest_path: PathBuf,
    value: Value,
    binary_relative: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Journal {
    state: String,
    version: String,
    target: String,
    new_binary: Option<String>,
    backup: Option<String>,
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn platform_binary_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "baton.exe"
    } else {
        "baton"
    }
}

fn resolve_install_dir(option: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = option {
        return Ok(path.to_path_buf());
    }
    let executable = std::env::current_exe()
        .map_err(|_| "unable to resolve current executable for update".to_string())?;
    let bin_dir = executable
        .parent()
        .ok_or_else(|| "unable to resolve install directory; pass --install-dir".to_string())?;
    if bin_dir.file_name().and_then(|name| name.to_str()) != Some("bin") {
        return Err("unable to infer install directory; pass --install-dir".to_string());
    }
    bin_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "unable to infer install directory; pass --install-dir".to_string())
}

fn validate_relative_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err("desktop install manifest binary path is invalid".to_string());
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) if !part.is_empty() => normalized.push(part),
            _ => return Err("desktop install manifest binary path is invalid".to_string()),
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err("desktop install manifest binary path is invalid".to_string());
    }
    Ok(normalized)
}

fn load_install_state(install_dir: &Path) -> Result<Option<InstallState>, String> {
    let manifest_path = install_dir.join(MANIFEST_NAME);
    if !manifest_path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(&manifest_path)
        .map_err(|_| "unable to read desktop install manifest".to_string())?;
    let value: Value =
        serde_json::from_str(&text).map_err(|_| "invalid desktop install manifest".to_string())?;
    if value.get("schema_version").and_then(Value::as_u64) != Some(1) {
        return Err("unsupported desktop install manifest version".to_string());
    }
    if !value.is_object() {
        return Err("invalid desktop install manifest".to_string());
    }
    let binary = value
        .get("binary")
        .and_then(Value::as_str)
        .ok_or_else(|| "desktop install manifest is missing the binary path".to_string())?;
    let binary_relative = validate_relative_path(Path::new(binary))?;
    Ok(Some(InstallState {
        manifest_path,
        value,
        binary_relative,
    }))
}

fn journal_path(install_dir: &Path) -> PathBuf {
    install_dir.join(JOURNAL_NAME)
}

fn replace_file(source: &Path, target: &Path) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        fs::rename(source, target).map_err(|_| "unable to replace target file".to_string())
    }
    #[cfg(windows)]
    {
        if !target.exists() {
            return fs::rename(source, target)
                .map_err(|_| "unable to replace target file".to_string());
        }
        let name = target
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("target");
        let backup = target.with_file_name(format!(".{name}.replace-{}.bak", std::process::id()));
        if backup.exists() {
            let _ = fs::remove_file(&backup);
        }
        fs::rename(target, &backup)
            .map_err(|_| "unable to replace target file; it may be in use".to_string())?;
        if fs::rename(source, target).is_err() {
            let _ = fs::rename(&backup, target);
            return Err("unable to replace target file; previous file restored".to_string());
        }
        let _ = fs::remove_file(&backup);
        Ok(())
    }
}

fn write_journal(install_dir: &Path, journal: &Journal) -> Result<(), String> {
    let path = journal_path(install_dir);
    let body =
        serde_json::to_vec(journal).map_err(|_| "unable to encode update journal".to_string())?;
    let temporary = install_dir.join(format!(".baton-journal-{}.tmp", std::process::id()));
    {
        let mut file =
            File::create(&temporary).map_err(|_| "unable to write update journal".to_string())?;
        file.write_all(&body)
            .map_err(|_| "unable to write update journal".to_string())?;
        file.sync_all()
            .map_err(|_| "unable to flush update journal".to_string())?;
    }
    if replace_file(&temporary, &path).is_err() {
        let _ = fs::remove_file(&temporary);
        return Err("unable to persist update journal".to_string());
    }
    Ok(())
}

fn clear_journal(install_dir: &Path) {
    let _ = fs::remove_file(journal_path(install_dir));
}

fn journal_file(install_dir: &Path, relative: &str) -> Result<PathBuf, String> {
    Ok(install_dir.join(validate_relative_path(Path::new(relative))?))
}

pub fn recover_install(install_dir: &Path) -> Result<(), String> {
    let path = journal_path(install_dir);
    if !path.exists() {
        return Ok(());
    }
    let text =
        fs::read_to_string(&path).map_err(|_| "unable to read update journal".to_string())?;
    let journal: Journal =
        serde_json::from_str(&text).map_err(|_| "invalid update journal".to_string())?;
    let target = journal_file(install_dir, &journal.target)?;
    let new_binary = journal
        .new_binary
        .as_deref()
        .map(|value| journal_file(install_dir, value))
        .transpose()?;
    let backup = journal
        .backup
        .as_deref()
        .map(|value| journal_file(install_dir, value))
        .transpose()?;
    if !target.exists() {
        let mut recovered = false;
        if let Some(new_binary) = &new_binary {
            if new_binary.exists() && fs::rename(new_binary, &target).is_ok() {
                recovered = true;
            }
        }
        if !recovered {
            if let Some(backup) = &backup {
                if backup.exists() && fs::rename(backup, &target).is_ok() {
                    recovered = true;
                }
            }
        }
        if !recovered {
            return Err("update recovery failed: installed binary is missing".to_string());
        }
    }
    if let Some(backup) = &backup {
        let _ = fs::remove_file(backup);
    }
    if let Some(new_binary) = &new_binary {
        let _ = fs::remove_file(new_binary);
    }
    clear_journal(install_dir);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    Zip,
    TarGz,
}

enum EntryKind {
    Binary,
    Version,
}

fn archive_kind(path: &Path) -> Result<ArchiveKind, String> {
    let mut file = File::open(path).map_err(|_| "unable to open update archive".to_string())?;
    let mut magic = [0u8; 4];
    let read = file
        .read(&mut magic)
        .map_err(|_| "unable to read update archive".to_string())?;
    if read >= 2 && magic[0] == 0x1f && magic[1] == 0x8b {
        Ok(ArchiveKind::TarGz)
    } else if read >= 2 && magic[0] == b'P' && magic[1] == b'K' {
        Ok(ArchiveKind::Zip)
    } else {
        Err("unsupported update archive format".to_string())
    }
}

fn classify_entry(name: &str, binary_name: &str) -> Result<Option<EntryKind>, String> {
    let normalized = name.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains('\0') {
        return Err("update archive contains an unsafe path".to_string());
    }
    let segments: Vec<&str> = normalized
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.is_empty()
        || segments
            .iter()
            .any(|segment| *segment == "." || *segment == "..")
    {
        return Err("update archive contains an unsafe path".to_string());
    }
    let is_binary = (segments.len() == 2 && segments[0] == "bin" && segments[1] == binary_name)
        || (segments.len() == 3 && segments[1] == "bin" && segments[2] == binary_name);
    if is_binary {
        return Ok(Some(EntryKind::Binary));
    }
    let is_version = (segments.len() == 1 && segments[0] == "VERSION")
        || (segments.len() == 2 && segments[1] == "VERSION");
    if is_version {
        return Ok(Some(EntryKind::Version));
    }
    Ok(None)
}

fn read_limited<R: Read>(reader: R, limit: u64) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut output)
        .map_err(|_| "unable to read update archive entry".to_string())?;
    if output.len() as u64 > limit {
        return Err("update archive entry is too large".to_string());
    }
    Ok(output)
}

fn read_archive_entries(path: &Path, binary_name: &str) -> Result<(Vec<u8>, String), String> {
    let kind = archive_kind(path)?;
    let mut entries = 0usize;
    let mut binary: Option<Vec<u8>> = None;
    let mut version: Option<String> = None;
    let mut accept = |kind: Option<EntryKind>, bytes: Vec<u8>| -> Result<(), String> {
        match kind {
            Some(EntryKind::Binary) => {
                if binary.is_some() {
                    return Err("update archive has duplicate binary entries".to_string());
                }
                binary = Some(bytes);
            }
            Some(EntryKind::Version) => {
                if version.is_some() {
                    return Err("update archive has duplicate version entries".to_string());
                }
                let text = String::from_utf8(bytes)
                    .map_err(|_| "update archive VERSION is not UTF-8".to_string())?;
                version = Some(text.trim().to_string());
            }
            None => {}
        }
        Ok(())
    };
    match kind {
        ArchiveKind::Zip => {
            let file = File::open(path).map_err(|_| "unable to open update archive".to_string())?;
            let mut archive =
                zip::ZipArchive::new(file).map_err(|_| "invalid update zip archive".to_string())?;
            if archive.len() > MAX_ARCHIVE_ENTRIES {
                return Err("update archive has too many entries".to_string());
            }
            for index in 0..archive.len() {
                let mut entry = archive
                    .by_index(index)
                    .map_err(|_| "invalid update zip entry".to_string())?;
                if entry.is_dir() {
                    continue;
                }
                entries += 1;
                if entries > MAX_ARCHIVE_ENTRIES {
                    return Err("update archive has too many entries".to_string());
                }
                let name = entry.name().to_string();
                let kind = classify_entry(&name, binary_name)?;
                match kind {
                    Some(EntryKind::Binary) => {
                        let bytes = read_limited(&mut entry, MAX_BINARY_BYTES)?;
                        accept(kind, bytes)?;
                    }
                    Some(EntryKind::Version) => {
                        let bytes = read_limited(&mut entry, MAX_VERSION_BYTES)?;
                        accept(kind, bytes)?;
                    }
                    None => {}
                }
            }
        }
        ArchiveKind::TarGz => {
            let file = File::open(path).map_err(|_| "unable to open update archive".to_string())?;
            let decoder = GzDecoder::new(file);
            let mut archive = tar::Archive::new(decoder);
            let entries_iter = archive
                .entries()
                .map_err(|_| "invalid update tar archive".to_string())?;
            for entry_result in entries_iter {
                let mut entry = entry_result.map_err(|_| "invalid update tar entry".to_string())?;
                if !entry.header().entry_type().is_file() {
                    continue;
                }
                entries += 1;
                if entries > MAX_ARCHIVE_ENTRIES {
                    return Err("update archive has too many entries".to_string());
                }
                let entry_path = entry
                    .path()
                    .map_err(|_| "invalid update tar entry path".to_string())?;
                let name = entry_path.to_string_lossy().to_string();
                let kind = classify_entry(&name, binary_name)?;
                match kind {
                    Some(EntryKind::Binary) => {
                        let bytes = read_limited(&mut entry, MAX_BINARY_BYTES)?;
                        accept(kind, bytes)?;
                    }
                    Some(EntryKind::Version) => {
                        let bytes = read_limited(&mut entry, MAX_VERSION_BYTES)?;
                        accept(kind, bytes)?;
                    }
                    None => {}
                }
            }
        }
    }
    let binary = binary.ok_or_else(|| format!("update archive is missing bin/{binary_name}"))?;
    if binary.is_empty() {
        return Err("update archive binary is empty".to_string());
    }
    let version = version.ok_or_else(|| "update archive is missing VERSION".to_string())?;
    Ok((binary, version))
}

fn write_new_binary(binary: &[u8], target: &Path) -> Result<PathBuf, String> {
    let parent = target
        .parent()
        .ok_or_else(|| "installed binary has no parent directory".to_string())?;
    fs::create_dir_all(parent).map_err(|_| "unable to create install directory".to_string())?;
    let name = target
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "installed binary name is invalid".to_string())?;
    let new_path = parent.join(format!(".{name}.new-{}", now_nanos()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&new_path)
        .map_err(|_| "unable to create staged binary".to_string())?;
    if file.write_all(binary).is_err() || file.sync_all().is_err() {
        let _ = fs::remove_file(&new_path);
        return Err("unable to write staged binary".to_string());
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::set_permissions(&new_path, fs::Permissions::from_mode(0o755)).is_err() {
            let _ = fs::remove_file(&new_path);
            return Err("unable to set staged binary permissions".to_string());
        }
    }
    Ok(new_path)
}

fn update_install_manifest(state: &InstallState, version: &str) -> Result<(), String> {
    let mut value = state.value.clone();
    let object = value
        .as_object_mut()
        .ok_or_else(|| "invalid desktop install manifest".to_string())?;
    object.insert("version".to_string(), Value::String(version.to_string()));
    let mut body = serde_json::to_vec_pretty(&value)
        .map_err(|_| "unable to encode desktop install manifest".to_string())?;
    body.push(b'\n');
    let temporary = state
        .manifest_path
        .with_file_name(format!(".{MANIFEST_NAME}.{}.tmp", std::process::id()));
    {
        let mut file = File::create(&temporary)
            .map_err(|_| "unable to write desktop install manifest".to_string())?;
        file.write_all(&body)
            .map_err(|_| "unable to write desktop install manifest".to_string())?;
        file.sync_all()
            .map_err(|_| "unable to flush desktop install manifest".to_string())?;
    }
    if replace_file(&temporary, &state.manifest_path).is_err() {
        let _ = fs::remove_file(&temporary);
        return Err("unable to replace desktop install manifest".to_string());
    }
    Ok(())
}

pub async fn apply_update(
    manifest_source: &str,
    install_dir: Option<&Path>,
    rollback_enforce: bool,
) -> Result<ApplyOutcome, String> {
    let install_dir = resolve_install_dir(install_dir)?;
    fs::create_dir_all(&install_dir)
        .map_err(|_| "unable to create install directory".to_string())?;
    recover_install(&install_dir)?;
    let install_state = load_install_state(&install_dir)?;
    let binary_relative = match &install_state {
        Some(state) => state.binary_relative.clone(),
        None => PathBuf::from("bin").join(platform_binary_name()),
    };
    let target = install_dir.join(&binary_relative);
    let binary_name = binary_relative
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "installed binary name is invalid".to_string())?
        .to_string();
    let manifest = fetch_manifest(manifest_source).await?;
    if rollback_enforce {
        guard_against_rollback_at(&manifest.version, &install_dir.join("update-state.json"))?;
    }
    let platform = platform_key()?;
    let Some(plan) = select_update(&manifest, &platform, APP_VERSION)? else {
        return Ok(ApplyOutcome::UpToDate {
            current: APP_VERSION.to_string(),
            latest: manifest.version,
        });
    };
    let staging = install_dir.join(format!(
        ".baton-update-{}-{}.artifact",
        std::process::id(),
        now_nanos()
    ));
    if let Err(error) = fetch_artifact(&plan.artifact.url, &plan.artifact.sha256, &staging).await {
        let _ = fs::remove_file(&staging);
        return Err(error);
    }
    let result = (|| -> Result<(), String> {
        let (binary, archive_version) = read_archive_entries(&staging, &binary_name)?;
        if archive_version != plan.version {
            return Err("update archive version does not match manifest".to_string());
        }
        let new_binary = write_new_binary(&binary, &target)?;
        let target_relative = binary_relative.to_string_lossy().to_string();
        let new_relative = new_binary
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| {
                binary_relative
                    .parent()
                    .unwrap_or_else(|| Path::new(""))
                    .join(name)
                    .to_string_lossy()
                    .to_string()
            })
            .ok_or_else(|| "staged binary name is invalid".to_string())?;
        let backup_name = format!(".{binary_name}.old-{}", now_nanos());
        let backup = binary_relative
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join(&backup_name);
        let backup_relative = backup.to_string_lossy().to_string();
        let backup_path = install_dir.join(&backup);
        let journal = Journal {
            state: "swapping".to_string(),
            version: plan.version.clone(),
            target: target_relative,
            new_binary: Some(new_relative),
            backup: Some(backup_relative),
        };
        if let Err(error) = write_journal(&install_dir, &journal) {
            let _ = fs::remove_file(&new_binary);
            return Err(error);
        }
        if target.exists() && fs::rename(&target, &backup_path).is_err() {
            let _ = fs::remove_file(&new_binary);
            clear_journal(&install_dir);
            return Err("unable to replace installed binary; stop Baton and retry".to_string());
        }
        if fs::rename(&new_binary, &target).is_err() {
            let _ = fs::remove_file(&new_binary);
            if backup_path.exists() {
                let _ = fs::rename(&backup_path, &target);
            }
            clear_journal(&install_dir);
            return Err("unable to replace installed binary; previous binary restored".to_string());
        }
        if let Some(state) = &install_state {
            update_install_manifest(state, &plan.version)?;
        }
        let _ = fs::remove_file(&backup_path);
        clear_journal(&install_dir);
        Ok(())
    })();
    let _ = fs::remove_file(&staging);
    result?;
    Ok(ApplyOutcome::Replaced {
        current: APP_VERSION.to_string(),
        version: plan.version,
        binary_path: target,
    })
}

fn apply_help() {
    println!(
        "Baton {APP_VERSION} updater apply\n\nUsage: baton update apply --manifest <path|url> [--install-dir <dir>]\n\nOptions:\n  --manifest <source>  Update manifest JSON file or HTTPS URL (remote manifests require a Minisign signature)\n  --install-dir <dir>  Installation directory (default: inferred from installed binary)\n  --help               Print update apply help"
    );
}

fn parse_apply_args(args: &[String]) -> Result<(String, Option<PathBuf>), String> {
    if args
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        apply_help();
        return Err(String::new());
    }
    let mut manifest: Option<String> = None;
    let mut install_dir: Option<PathBuf> = None;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--manifest" => {
                index += 1;
                manifest = Some(
                    args.get(index)
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| "missing value for --manifest".to_string())?
                        .clone(),
                );
            }
            "--install-dir" => {
                index += 1;
                install_dir = Some(PathBuf::from(
                    args.get(index)
                        .filter(|value| !value.is_empty())
                        .ok_or_else(|| "missing value for --install-dir".to_string())?,
                ));
            }
            other => return Err(format!("unknown update apply argument: {other}")),
        }
        index += 1;
    }
    Ok((
        manifest.ok_or_else(|| "missing --manifest".to_string())?,
        install_dir,
    ))
}

pub async fn run_cli(args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) != Some("apply") {
        return Err(
            "usage: baton update apply --manifest <path|url> [--install-dir <dir>]".to_string(),
        );
    }
    let (manifest, install_dir) = match parse_apply_args(&args[1..]) {
        Ok(values) => values,
        Err(message) if message.is_empty() => return Ok(()),
        Err(message) => return Err(message),
    };
    match apply_update(&manifest, install_dir.as_deref(), true).await? {
        ApplyOutcome::UpToDate { current, latest } => {
            println!(
                "{}",
                serde_json::json!({
                    "status": "up-to-date",
                    "current": current,
                    "latest": latest,
                })
            );
        }
        ApplyOutcome::Replaced {
            current,
            version,
            binary_path,
        } => {
            println!(
                "{}",
                serde_json::json!({
                    "status": "replaced",
                    "current": current,
                    "version": version,
                    "binary": binary_path.display().to_string(),
                })
            );
        }
    }
    Ok(())
}
