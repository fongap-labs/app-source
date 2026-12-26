use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

static KEYRING_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

pub fn resolve_optional_secret(
    env_name: Option<&str>,
    file: Option<&Path>,
) -> Result<Option<String>, String> {
    if let Some(path) = file {
        let content = fs::read_to_string(path)
            .map_err(|error| format!("unable to read secret file: {error}"))?;
        let trimmed = content.trim_end_matches(['\r', '\n']).to_string();
        if trimmed.is_empty() {
            return Err("secret file is empty".to_string());
        }
        return Ok(Some(trimmed));
    }
    let Some(name) = env_name else {
        return Ok(None);
    };
    match env::var(name) {
        Ok(value) => {
            let trimmed = value.trim_end_matches(['\r', '\n']).to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err("secret environment variable is not valid UTF-8".to_string())
        }
    }
}

pub fn resolve_required_secret(
    env_name: Option<&str>,
    file: Option<&Path>,
) -> Result<String, String> {
    resolve_optional_secret(env_name, file)?.ok_or_else(|| "secret is not configured".to_string())
}

pub fn resolve_keyring_secret(service: &str, account: &str) -> Result<String, String> {
    let cache_key = format!("{service}\0{account}");
    let cache = KEYRING_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(cached) = cache
        .lock()
        .map_err(|_| "credential cache unavailable".to_string())?
        .get(&cache_key)
        .cloned()
    {
        return Ok(cached);
    }
    let entry = keyring::Entry::new(service, account)
        .map_err(|_| "unable to open system credential store".to_string())?;
    let secret = entry
        .get_password()
        .map_err(|_| "credential is not available in system credential store".to_string())?;
    let trimmed = secret.trim_end_matches(['\r', '\n']).to_string();
    if trimmed.trim().is_empty() {
        return Err("credential from system credential store is empty".to_string());
    }
    cache
        .lock()
        .map_err(|_| "credential cache unavailable".to_string())?
        .insert(cache_key, trimmed.clone());
    Ok(trimmed)
}

pub fn set_keyring_secret(service: &str, account: &str, secret: &str) -> Result<(), String> {
    if secret.trim().is_empty() {
        return Err("credential must not be empty".to_string());
    }
    let entry = keyring::Entry::new(service, account)
        .map_err(|_| "unable to open system credential store".to_string())?;
    entry
        .set_password(secret)
        .map_err(|_| "unable to save credential in system credential store".to_string())?;
    let cache_key = format!("{service}\0{account}");
    let cache = KEYRING_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut map) = cache.lock() {
        map.insert(cache_key, secret.trim_end_matches(['\r', '\n']).to_string());
    }
    Ok(())
}

pub fn delete_keyring_secret(service: &str, account: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(service, account)
        .map_err(|_| "unable to open system credential store".to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(_) => return Err("unable to delete credential from system credential store".to_string()),
    }
    let cache_key = format!("{service}\0{account}");
    let cache = KEYRING_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut map) = cache.lock() {
        map.remove(&cache_key);
    }
    Ok(())
}
