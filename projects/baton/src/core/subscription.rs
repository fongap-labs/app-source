use crate::app::random_hex;
use crate::config::credential::{delete_keyring_secret, set_keyring_secret};
use crate::storage::atomic_write;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::signature::{self, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const SIWC_PROVIDER: &str = "chatgpt-siwc";
const KEYRING_SERVICE: &str = "baton";
const SIWC_DYNAMIC_CLIENT: &str = "dynamic_agent_client";
const SIWC_AGENT_NAME: &str = "Baton";
const SIWC_SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const LOGIN_TIMEOUT_SECS: u64 = 600;
const TOKEN_REFRESH_MARGIN_MS: u64 = 180_000;

#[derive(Debug, Clone)]
pub struct SubscriptionEndpoints {
    pub authorize_url: String,
    pub token_url: String,
    pub jwks_url: String,
    pub api_base: String,
    pub resource: String,
    pub issuer: String,
}

impl Default for SubscriptionEndpoints {
    fn default() -> Self {
        Self {
            authorize_url: env_or("BATON_SIWC_AUTHORIZE_URL", "https://auth.openai.com/api/accounts/authorize"),
            token_url: env_or("BATON_SIWC_TOKEN_URL", "https://auth.openai.com/api/accounts/oauth/token"),
            jwks_url: env_or("BATON_SIWC_JWKS_URL", "https://auth.openai.com/.well-known/jwks.json"),
            api_base: env_or("BATON_SIWC_API_BASE", "https://api.openai.com/v1"),
            resource: env_or("BATON_SIWC_RESOURCE", "https://api.openai.com/v1"),
            issuer: env_or("BATON_SIWC_ISSUER", "https://auth.openai.com"),
        }
    }
}

fn env_or(name: &str, fallback: &str) -> String {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriptionCredential {
    pub account_id: String,
    pub provider: String,
    pub client_id: String,
    pub host_id: String,
    pub email: Option<String>,
    pub subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    pub access_token: String,
    pub refresh_token: String,
    pub scopes: Vec<String>,
    pub expires_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LoginStatus {
    Pending,
    Success {
        account_id: String,
        email: Option<String>,
    },
    Failed {
        code: &'static str,
        message: String,
    },
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginStart {
    pub login_id: String,
    pub authorize_url: String,
    pub provider: String,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubscriptionInfo {
    pub account_id: String,
    pub provider: String,
    pub email: Option<String>,
    pub subject: String,
    pub status: String,
    pub scopes: Vec<String>,
    pub expires_at_ms: u64,
    pub updated_at_ms: u64,
    pub models: Vec<String>,
    pub quota: QuotaInfo,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuotaInfo {
    pub available: bool,
    pub plan: Option<String>,
    pub remaining: Option<f64>,
    pub used_percent: Option<f64>,
    pub period: Option<String>,
    pub resets_at: Option<String>,
    pub updated_at_ms: Option<u64>,
    pub message: Option<String>,
}

impl Default for QuotaInfo {
    fn default() -> Self {
        Self {
            available: false,
            plan: None,
            remaining: None,
            used_percent: None,
            period: None,
            resets_at: None,
            updated_at_ms: None,
            message: Some("暂不可用".to_string()),
        }
    }
}

#[derive(Debug)]
pub enum SubError {
    UnsupportedProvider(String),
    InvalidState,
    LoginNotFound,
    LoginExpired,
    LoginCancelled,
    PlanUsageNotGranted,
    CredentialMissing(String),
    Upstream(String),
    TokenRefreshFailed(String),
}

impl SubError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedProvider(_) => "UNSUPPORTED_SUBSCRIPTION_PROVIDER",
            Self::InvalidState => "INVALID_LOGIN_STATE",
            Self::LoginNotFound => "LOGIN_NOT_FOUND",
            Self::LoginExpired => "LOGIN_EXPIRED",
            Self::LoginCancelled => "LOGIN_CANCELLED",
            Self::PlanUsageNotGranted => "PLAN_USAGE_NOT_GRANTED",
            Self::CredentialMissing(_) => "SUBSCRIPTION_CREDENTIAL_MISSING",
            Self::Upstream(_) => "SUBSCRIPTION_UPSTREAM_ERROR",
            Self::TokenRefreshFailed(_) => "SUBSCRIPTION_REFRESH_FAILED",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::UnsupportedProvider(provider) => format!("unsupported subscription provider: {provider}"),
            Self::InvalidState => "invalid OAuth state".to_string(),
            Self::LoginNotFound => "login attempt not found".to_string(),
            Self::LoginExpired => "login attempt expired".to_string(),
            Self::LoginCancelled => "login cancelled by user".to_string(),
            Self::PlanUsageNotGranted => "ChatGPT plan usage permission was not granted".to_string(),
            Self::CredentialMissing(id) => format!("credential missing for subscription {id}"),
            Self::Upstream(message) | Self::TokenRefreshFailed(message) => message.clone(),
        }
    }
}

#[derive(Clone)]
struct PendingLogin {
    nonce: String,
    verifier: String,
    redirect_uri: String,
    client_id: String,
    created_at: Instant,
    status: LoginStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscriptionOperation {
    LoginStart,
    LoginFinish,
    Cancel,
    Refresh,
    Validate,
    ListModels,
    GetQuota,
    SendRequest,
    Logout,
}

#[derive(Default)]
pub struct SubscriptionManager {
    pending: Mutex<HashMap<String, PendingLogin>>,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

fn base64url(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

fn valid_account_id(account_id: &str) -> bool {
    !account_id.is_empty()
        && account_id.len() <= 128
        && account_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn credential_key(account_id: &str) -> String {
    format!("subscription:{account_id}")
}

fn credential_path(data_dir: &Path, account_id: &str) -> PathBuf {
    data_dir
        .join("subscriptions")
        .join(format!("{account_id}.json"))
}

pub fn load_credential(data_dir: &Path, account_id: &str) -> Result<SubscriptionCredential, SubError> {
    if !valid_account_id(account_id) {
        return Err(SubError::CredentialMissing(account_id.to_string()));
    }
    let key = credential_key(account_id);
    if let Ok(raw) = crate::config::credential::resolve_keyring_secret(KEYRING_SERVICE, &key) {
        if let Ok(credential) = serde_json::from_str::<SubscriptionCredential>(&raw) {
            return Ok(credential);
        }
    }
    let path = credential_path(data_dir, account_id);
    let raw = std::fs::read_to_string(&path)
        .map_err(|_| SubError::CredentialMissing(account_id.to_string()))?;
    serde_json::from_str(&raw).map_err(|_| SubError::CredentialMissing(account_id.to_string()))
}

pub fn upstream_id(account_id: &str) -> String {
    format!("sub-{account_id}")
}

pub fn save_credential(data_dir: &Path, credential: &SubscriptionCredential) -> Result<(), SubError> {
    if !valid_account_id(&credential.account_id) {
        return Err(SubError::Upstream("invalid account id".to_string()));
    }
    let raw = serde_json::to_vec(credential)
        .map_err(|error| SubError::Upstream(error.to_string()))?;
    let key = credential_key(&credential.account_id);
    let upstream_key = format!("upstream:{}", upstream_id(&credential.account_id));
    let token_path = credential_path(data_dir, &upstream_id(&credential.account_id))
        .with_extension("token");
    let keyring_ok = set_keyring_secret(KEYRING_SERVICE, &upstream_key, &credential.access_token).is_ok();
    if keyring_ok && token_path.exists() {
        let _ = std::fs::remove_file(&token_path);
    }
    if !keyring_ok {
        atomic_write(&token_path, credential.access_token.as_bytes(), true)
            .map_err(|error| SubError::Upstream(format!("unable to store access token: {error}")))?;
    }
    if set_keyring_secret(KEYRING_SERVICE, &key, &String::from_utf8_lossy(&raw)).is_ok() {
        let path = credential_path(data_dir, &credential.account_id);
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        return Ok(());
    }
    let path = credential_path(data_dir, &credential.account_id);
    atomic_write(&path, &raw, true)
        .map_err(|error| SubError::Upstream(format!("unable to store credential: {error}")))
}

pub fn delete_credential(data_dir: &Path, account_id: &str) -> Result<(), SubError> {
    if !valid_account_id(account_id) {
        return Err(SubError::CredentialMissing(account_id.to_string()));
    }
    let _ = delete_keyring_secret(KEYRING_SERVICE, &credential_key(account_id));
    let _ = delete_keyring_secret(KEYRING_SERVICE, &format!("upstream:{}", upstream_id(account_id)));
    let token_path = credential_path(data_dir, &upstream_id(account_id)).with_extension("token");
    if token_path.exists() {
        let _ = std::fs::remove_file(&token_path);
    }
    let path = credential_path(data_dir, account_id);
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

pub fn load_host_id(data_dir: &Path) -> Result<String, SubError> {
    let path = data_dir.join("siwc-host-id");
    if let Ok(value) = std::fs::read_to_string(&path) {
        let trimmed = value.trim();
        if trimmed.starts_with("urn:uuid:") {
            return Ok(trimmed.to_string());
        }
    }
    let bytes = random_hex(16);
    let uuid = format!(
        "{}-{}-4{}-{}-{}",
        &bytes[0..8],
        &bytes[8..12],
        &bytes[13..16],
        &bytes[16..20],
        &bytes[20..32]
    );
    let host_id = format!("urn:uuid:{uuid}");
    atomic_write(&path, host_id.as_bytes(), true)
        .map_err(|error| SubError::Upstream(format!("unable to persist host id: {error}")))?;
    Ok(host_id)
}

impl SubscriptionManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn login_start(&self, provider: &str, data_dir: &Path) -> Result<LoginStart, SubError> {
        if provider != SIWC_PROVIDER {
            return Err(SubError::UnsupportedProvider(provider.to_string()));
        }
        let endpoints = SubscriptionEndpoints::default();
        let state = random_hex(24);
        let nonce = random_hex(24);
        let verifier = base64url(&random_hex_bytes(32));
        let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
        let port = env_or_callback_port();
        let redirect_uri = format!("http://127.0.0.1:{port}/auth/callback");
        let host_id = load_host_id(data_dir)?;
        let mut query = vec![
            ("response_type", "code".to_string()),
            ("redirect_uri", redirect_uri.clone()),
            ("scope", SIWC_SCOPES.to_string()),
            ("resource", endpoints.resource.clone()),
            ("state", state.clone()),
            ("nonce", nonce.clone()),
            ("code_challenge_method", "S256".to_string()),
            ("code_challenge", challenge),
            ("ext_agent_host_id", host_id),
        ];
        let saved_client = std::env::var("BATON_SIWC_CLIENT_ID")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let client_id = saved_client.clone().unwrap_or_else(|| SIWC_DYNAMIC_CLIENT.to_string());
        query.insert(0, ("client_id", client_id.clone()));
        if saved_client.is_none() {
            query.push(("agent_name_hint", SIWC_AGENT_NAME.to_string()));
        }
        let authorize_url = format!(
            "{}?{}",
            endpoints.authorize_url,
            query
                .iter()
                .map(|(key, value)| format!(
                    "{}={}",
                    url::form_urlencoded::byte_serialize(key.as_bytes()).collect::<String>(),
                    url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>()
                ))
                .collect::<Vec<_>>()
                .join("&")
        );
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|_, entry| entry.created_at.elapsed().as_secs() < LOGIN_TIMEOUT_SECS);
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                state.clone(),
                PendingLogin {
                    nonce,
                    verifier,
                    redirect_uri,
                    client_id,
                    created_at: Instant::now(),
                    status: LoginStatus::Pending,
                },
            );
        Ok(LoginStart {
            login_id: state,
            authorize_url,
            provider: provider.to_string(),
            expires_at_ms: now_millis() + LOGIN_TIMEOUT_SECS * 1000,
        })
    }

    pub fn login_status(&self, login_id: &str) -> Result<LoginStatus, SubError> {
        let guard = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = guard.get(login_id).ok_or(SubError::LoginNotFound)?;
        if entry.created_at.elapsed().as_secs() >= LOGIN_TIMEOUT_SECS {
            return Ok(LoginStatus::Failed {
                code: "LOGIN_EXPIRED",
                message: "Login timed out.".to_string(),
            });
        }
        Ok(entry.status.clone())
    }

    pub fn cancel(&self, login_id: &str) -> Result<(), SubError> {
        let mut guard = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = guard.get_mut(login_id).ok_or(SubError::LoginNotFound)?;
        entry.status = LoginStatus::Cancelled;
        Ok(())
    }

    pub async fn handle_callback(
        &self,
        state: &str,
        code: Option<&str>,
        issued_client_id: Option<&str>,
        error: Option<&str>,
        data_dir: &Path,
        http: &reqwest::Client,
    ) -> LoginStatus {
        let pending = {
            let guard = self
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            guard.get(state).cloned()
        };
        let Some(pending) = pending else {
            return LoginStatus::Failed {
                code: "INVALID_LOGIN_STATE",
                message: "Invalid or expired login state.".to_string(),
            };
        };
        if pending.created_at.elapsed().as_secs() >= LOGIN_TIMEOUT_SECS {
            return LoginStatus::Failed {
                code: "LOGIN_EXPIRED",
                message: "Login timed out.".to_string(),
            };
        }
        let result = match error {
            Some(code) if code == "access_denied" => Err(SubError::LoginCancelled),
            Some(code) => Err(SubError::Upstream(format!("authorization error: {code}"))),
            None => self
                .complete_login(&pending, code, issued_client_id, data_dir, http)
                .await,
        };
        let status = match result {
            Ok((account_id, email)) => LoginStatus::Success { account_id, email },
            Err(failure) => LoginStatus::Failed {
                code: failure.code(),
                message: failure.message(),
            },
        };
        if let Some(entry) = self
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_mut(state)
        {
            entry.status = status.clone();
        }
        status
    }

    async fn complete_login(
        &self,
        pending: &PendingLogin,
        code: Option<&str>,
        issued_client_id: Option<&str>,
        data_dir: &Path,
        http: &reqwest::Client,
    ) -> Result<(String, Option<String>), SubError> {
        let code = code.ok_or(SubError::InvalidState)?;
        let endpoints = SubscriptionEndpoints::default();
        let is_new_registration = pending.client_id == SIWC_DYNAMIC_CLIENT;
        let client_id = if is_new_registration {
            let issued = issued_client_id.ok_or(SubError::InvalidState)?;
            if issued == SIWC_DYNAMIC_CLIENT {
                return Err(SubError::InvalidState);
            }
            issued.to_string()
        } else {
            if let Some(issued) = issued_client_id {
                if issued != pending.client_id {
                    return Err(SubError::InvalidState);
                }
            }
            pending.client_id.clone()
        };
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", client_id.as_str()),
            ("code", code),
            ("code_verifier", pending.verifier.as_str()),
            ("redirect_uri", pending.redirect_uri.as_str()),
            ("resource", endpoints.resource.as_str()),
        ];
        let response = http
            .post(&endpoints.token_url)
            .form(&form)
            .send()
            .await
            .map_err(|error| SubError::Upstream(error.to_string()))?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            return Err(SubError::Upstream(format!("token exchange failed (HTTP {status})")));
        }
        let token: Value = response
            .json()
            .await
            .map_err(|error| SubError::Upstream(error.to_string()))?;
        let scopes = token
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .split_whitespace()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        if !scopes.iter().any(|scope| scope == "chatgpt.tokens.use.direct") {
            return Err(SubError::PlanUsageNotGranted);
        }
        let id_token = token.get("id_token").and_then(Value::as_str);
        let claims = match id_token {
            Some(raw) => verify_id_token(raw, &endpoints, &client_id, &pending.nonce, http).await?,
            None => return Err(SubError::InvalidState),
        };
        let subject = claims
            .get("sub")
            .and_then(Value::as_str)
            .ok_or(SubError::InvalidState)?
            .to_string();
        let email = claims
            .get("email")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let account_id = format!("siwc-{}", &Sha256::digest(subject.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect::<String>());
        let credential = SubscriptionCredential {
            account_id: account_id.clone(),
            provider: SIWC_PROVIDER.to_string(),
            client_id,
            host_id: load_host_id(data_dir)?,
            email: email.clone(),
            subject,
            id_token: id_token.map(ToString::to_string),
            access_token: token
                .get("access_token")
                .and_then(Value::as_str)
                .ok_or(SubError::InvalidState)?
                .to_string(),
            refresh_token: token
                .get("refresh_token")
                .and_then(Value::as_str)
                .ok_or(SubError::InvalidState)?
                .to_string(),
            scopes,
            expires_at_ms: now_millis()
                + token
                    .get("expires_in")
                    .and_then(Value::as_u64)
                    .unwrap_or(3600)
                    * 1000,
            updated_at_ms: now_millis(),
        };
        save_credential(data_dir, &credential)?;
        Ok((account_id, email))
    }

    pub async fn refresh(
        &self,
        account_id: &str,
        data_dir: &Path,
        http: &reqwest::Client,
    ) -> Result<SubscriptionCredential, SubError> {
        let mut credential = load_credential(data_dir, account_id)?;
        if credential.provider != SIWC_PROVIDER {
            return Err(SubError::UnsupportedProvider(credential.provider.clone()));
        }
        let endpoints = SubscriptionEndpoints::default();
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", credential.client_id.as_str()),
            ("refresh_token", credential.refresh_token.as_str()),
            ("resource", endpoints.resource.as_str()),
        ];
        let response = http
            .post(&endpoints.token_url)
            .form(&form)
            .send()
            .await
            .map_err(|error| SubError::TokenRefreshFailed(error.to_string()))?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            return Err(SubError::TokenRefreshFailed(format!(
                "token refresh rejected (HTTP {status})"
            )));
        }
        let token: Value = response
            .json()
            .await
            .map_err(|error| SubError::TokenRefreshFailed(error.to_string()))?;
        credential.access_token = token
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| SubError::TokenRefreshFailed("missing access token".to_string()))?
            .to_string();
        if let Some(refresh) = token.get("refresh_token").and_then(Value::as_str) {
            credential.refresh_token = refresh.to_string();
        }
        if let Some(id) = token.get("id_token").and_then(Value::as_str) {
            credential.id_token = Some(id.to_string());
        }
        if let Some(scope) = token.get("scope").and_then(Value::as_str) {
            credential.scopes = scope.split_whitespace().map(ToString::to_string).collect();
        }
        credential.expires_at_ms = now_millis()
            + token
                .get("expires_in")
                .and_then(Value::as_u64)
                .unwrap_or(3600)
                * 1000;
        credential.updated_at_ms = now_millis();
        save_credential(data_dir, &credential)?;
        Ok(credential)
    }

    pub async fn valid_credential(
        &self,
        account_id: &str,
        data_dir: &Path,
        http: &reqwest::Client,
    ) -> Result<SubscriptionCredential, SubError> {
        let credential = load_credential(data_dir, account_id)?;
        if credential.expires_at_ms <= now_millis() + TOKEN_REFRESH_MARGIN_MS {
            return self.refresh(account_id, data_dir, http).await;
        }
        Ok(credential)
    }

    pub async fn list_models(
        &self,
        account_id: &str,
        data_dir: &Path,
        http: &reqwest::Client,
    ) -> Result<Vec<String>, SubError> {
        let credential = self.valid_credential(account_id, data_dir, http).await?;
        let endpoints = SubscriptionEndpoints::default();
        let response = http
            .get(format!("{}/models", endpoints.api_base.trim_end_matches('/')))
            .bearer_auth(&credential.access_token)
            .send()
            .await
            .map_err(|error| SubError::Upstream(error.to_string()))?;
        if response.status().as_u16() == 401 {
            let refreshed = self.refresh(account_id, data_dir, http).await?;
            return fetch_models(http, &endpoints, &refreshed.access_token).await;
        }
        if !response.status().is_success() {
            return Err(SubError::Upstream(format!(
                "model discovery failed (HTTP {})",
                response.status().as_u16()
            )));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| SubError::Upstream(error.to_string()))?;
        Ok(parse_model_catalog(&body))
    }

    pub async fn validate(
        &self,
        account_id: &str,
        data_dir: &Path,
        http: &reqwest::Client,
    ) -> Result<SubscriptionInfo, SubError> {
        let credential = self.valid_credential(account_id, data_dir, http).await?;
        let models = self.list_models(account_id, data_dir, http).await?;
        Ok(SubscriptionInfo {
            account_id: credential.account_id.clone(),
            provider: credential.provider.clone(),
            email: credential.email.clone(),
            subject: redact_subject(&credential.subject),
            status: "active".to_string(),
            scopes: credential.scopes.clone(),
            expires_at_ms: credential.expires_at_ms,
            updated_at_ms: credential.updated_at_ms,
            models,
            quota: self.get_quota(account_id),
        })
    }

    pub fn get_quota(&self, _account_id: &str) -> QuotaInfo {
        QuotaInfo::default()
    }

    pub async fn send_request(
        &self,
        account_id: &str,
        model: &str,
        prompt: &str,
        data_dir: &Path,
        http: &reqwest::Client,
    ) -> Result<Value, SubError> {
        let credential = self.valid_credential(account_id, data_dir, http).await?;
        let endpoints = SubscriptionEndpoints::default();
        let body = json!({
            "model": model,
            "input": [{"role": "user", "content": prompt}],
            "store": false,
            "stream": true,
        });
        let response = http
            .post(format!("{}/responses", endpoints.api_base.trim_end_matches('/')))
            .bearer_auth(&credential.access_token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|error| SubError::Upstream(error.to_string()))?;
        let status = response.status().as_u16();
        if status == 401 {
            let refreshed = self.refresh(account_id, data_dir, http).await?;
            return send_responses(http, &endpoints, &refreshed.access_token, model, prompt).await;
        }
        if !response.status().is_success() {
            return Err(SubError::Upstream(format!(
                "Responses API failed (HTTP {status})"
            )));
        }
        let text = response
            .text()
            .await
            .map_err(|error| SubError::Upstream(error.to_string()))?;
        parse_responses_stream(&text)
    }

    pub fn logout(&self, account_id: &str, data_dir: &Path) -> Result<(), SubError> {
        delete_credential(data_dir, account_id)
    }
}

async fn fetch_models(
    http: &reqwest::Client,
    endpoints: &SubscriptionEndpoints,
    access_token: &str,
) -> Result<Vec<String>, SubError> {
    let response = http
        .get(format!("{}/models", endpoints.api_base.trim_end_matches('/')))
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|error| SubError::Upstream(error.to_string()))?;
    if !response.status().is_success() {
        return Err(SubError::Upstream(format!(
            "model discovery failed (HTTP {})",
            response.status().as_u16()
        )));
    }
    let body: Value = response
        .json()
        .await
        .map_err(|error| SubError::Upstream(error.to_string()))?;
    Ok(parse_model_catalog(&body))
}

pub fn parse_model_catalog(body: &Value) -> Vec<String> {
    let entries = body
        .get("models")
        .or_else(|| body.get("data"))
        .and_then(Value::as_array);
    entries
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    item.get("visibility")
                        .and_then(Value::as_str)
                        .map(|visibility| visibility == "list")
                        .unwrap_or(true)
                })
                .filter_map(|item| {
                    item.get("slug")
                        .or_else(|| item.get("id"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string)
                })
                .filter(|id| !id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

async fn send_responses(
    http: &reqwest::Client,
    endpoints: &SubscriptionEndpoints,
    access_token: &str,
    model: &str,
    prompt: &str,
) -> Result<Value, SubError> {
    let body = json!({
        "model": model,
        "input": [{"role": "user", "content": prompt}],
        "store": false,
        "stream": true,
    });
    let response = http
        .post(format!("{}/responses", endpoints.api_base.trim_end_matches('/')))
        .bearer_auth(access_token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|error| SubError::Upstream(error.to_string()))?;
    if !response.status().is_success() {
        return Err(SubError::Upstream(format!(
            "Responses API failed (HTTP {})",
            response.status().as_u16()
        )));
    }
    let text = response
        .text()
        .await
        .map_err(|error| SubError::Upstream(error.to_string()))?;
    parse_responses_stream(&text)
}

pub fn parse_responses_stream(sse: &str) -> Result<Value, SubError> {
    let mut completed = false;
    let mut output = String::new();
    for block in sse.split("\n\n") {
        let data = block
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .collect::<Vec<_>>()
            .join("\n");
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        match event.get("type").and_then(Value::as_str) {
            Some("response.output_text.delta") => {
                if let Some(delta) = event.get("delta").and_then(Value::as_str) {
                    output.push_str(delta);
                }
            }
            Some("response.completed") => completed = true,
            Some("response.failed") => {
                return Err(SubError::Upstream("response.failed".to_string()));
            }
            _ => {}
        }
    }
    if !completed {
        return Err(SubError::Upstream("response stream ended without completion".to_string()));
    }
    Ok(json!({"completed": true, "text": output}))
}

fn redact_subject(subject: &str) -> String {
    if subject.len() <= 6 {
        "***".to_string()
    } else {
        format!("{}…{}", &subject[..4], &subject[subject.len() - 2..])
    }
}

fn random_hex_bytes(count: usize) -> Vec<u8> {
    use rand::RngCore;
    let mut bytes = vec![0u8; count];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes
}

pub fn callback_port() -> u16 {
    env_or_callback_port()
}

fn env_or_callback_port() -> u16 {
    std::env::var("BATON_SIWC_CALLBACK_PORT")
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .unwrap_or(1455)
}

async fn verify_id_token(
    raw: &str,
    endpoints: &SubscriptionEndpoints,
    client_id: &str,
    nonce: &str,
    http: &reqwest::Client,
) -> Result<Value, SubError> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 3 {
        return Err(SubError::InvalidState);
    }
    let header: Value = URL_SAFE_NO_PAD
        .decode(parts[0])
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(SubError::InvalidState)?;
    let alg = header.get("alg").and_then(Value::as_str).unwrap_or_default();
    let kid = header.get("kid").and_then(Value::as_str).unwrap_or_default();
    let jwks: Value = http
        .get(&endpoints.jwks_url)
        .send()
        .await
        .map_err(|error| SubError::Upstream(error.to_string()))?
        .json()
        .await
        .map_err(|error| SubError::Upstream(error.to_string()))?;
    let jwk = jwks
        .get("keys")
        .and_then(Value::as_array)
        .and_then(|keys| keys.iter().find(|key| key.get("kid").and_then(Value::as_str) == Some(kid)))
        .ok_or(SubError::InvalidState)?;
    let message = format!("{}.{}", parts[0], parts[1]);
    let signature = URL_SAFE_NO_PAD
        .decode(parts[2])
        .map_err(|_| SubError::InvalidState)?;
    let verified = match (alg, jwk.get("kty").and_then(Value::as_str)) {
        ("RS256", Some("RSA")) => {
            let n = URL_SAFE_NO_PAD
                .decode(jwk.get("n").and_then(Value::as_str).ok_or(SubError::InvalidState)?)
                .map_err(|_| SubError::InvalidState)?;
            let e = URL_SAFE_NO_PAD
                .decode(jwk.get("e").and_then(Value::as_str).ok_or(SubError::InvalidState)?)
                .map_err(|_| SubError::InvalidState)?;
            signature::RsaPublicKeyComponents { n: &n, e: &e }
                .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message.as_bytes(), &signature)
                .is_ok()
        }
        ("ES256", Some("EC")) => {
            let x = URL_SAFE_NO_PAD
                .decode(jwk.get("x").and_then(Value::as_str).ok_or(SubError::InvalidState)?)
                .map_err(|_| SubError::InvalidState)?;
            let y = URL_SAFE_NO_PAD
                .decode(jwk.get("y").and_then(Value::as_str).ok_or(SubError::InvalidState)?)
                .map_err(|_| SubError::InvalidState)?;
            if x.len() != 32 || y.len() != 32 {
                return Err(SubError::InvalidState);
            }
            let mut point = Vec::with_capacity(65);
            point.push(0x04);
            point.extend_from_slice(&x);
            point.extend_from_slice(&y);
            UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, &point)
                .verify(message.as_bytes(), &signature)
                .is_ok()
        }
        _ => false,
    };
    if !verified {
        tracing::warn!(alg, kid, "ID token signature verification failed");
        return Err(SubError::InvalidState);
    }
    let claims: Value = URL_SAFE_NO_PAD
        .decode(parts[1])
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(SubError::InvalidState)?;
    let nonce_matches = claims.get("nonce").and_then(Value::as_str) == Some(nonce);
    if claims.get("iss").and_then(Value::as_str) != Some(endpoints.issuer.as_str())
        || claims.get("aud").and_then(Value::as_str) != Some(client_id)
        || !nonce_matches
        || claims.get("exp").and_then(Value::as_u64).unwrap_or(0) <= now_millis() / 1000
    {
        tracing::warn!(
            expected_iss = %endpoints.issuer,
            expected_aud = %client_id,
            iss = ?claims.get("iss"),
            aud = ?claims.get("aud"),
            %nonce_matches,
            "ID token claims validation failed"
        );
        return Err(SubError::InvalidState);
    }
    Ok(claims)
}
