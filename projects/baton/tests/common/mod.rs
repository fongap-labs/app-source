#![allow(dead_code)]

use baton::app::{AppState, random_hex};
use baton::config::Config;
use baton::server;
use serde_json::Value;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub const ADMIN_TOKEN: &str = "test-admin-token-value";
pub const GATEWAY_KEY: &str = "test-gateway-key-value";

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        let base = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = base.join(format!(
            "{prefix}-{}-{}-{unique}",
            std::process::id(),
            random_hex(4)
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self { path }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn write_file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, content).expect("write temp file");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct TestApp {
    pub state: Arc<AppState>,
    pub base: String,
    handle: JoinHandle<()>,
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

pub fn base_config(temp: &TempDir) -> Config {
    let admin_file = temp.write_file("admin.token", ADMIN_TOKEN);
    let gateway_file = temp.write_file("gateway.key", GATEWAY_KEY);
    let mut config = Config::default();
    config.server.admin_token_env = None;
    config.server.admin_token_file = Some(admin_file);
    config.server.gateway_key_env = None;
    config.server.gateway_key_file = Some(gateway_file);
    config.storage.data_dir = Some(temp.path().join("data"));
    config.storage.persist_usage = false;
    config
}

pub async fn start_site(config: Config, temp: &TempDir) -> TestApp {
    let config = config.normalized().expect("valid config");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address: SocketAddr = listener.local_addr().expect("addr");
    let state = AppState::build(
        config,
        Some(temp.path().join("config.json")),
        true,
        "127.0.0.1".to_string(),
        address.port(),
    )
    .expect("build state");
    let router = server::build_router(state.clone());
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    TestApp {
        state,
        base: format!("http://127.0.0.1:{}", address.port()),
        handle,
    }
}

pub struct MockUpstream {
    pub base: String,
    pub handle: JoinHandle<()>,
}

impl Drop for MockUpstream {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

pub async fn start_mock(router: axum::Router) -> MockUpstream {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let address = listener.local_addr().expect("mock addr");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    MockUpstream {
        base: format!("http://127.0.0.1:{}", address.port()),
        handle,
    }
}

pub fn parse_json(body: &str) -> Value {
    serde_json::from_str(body).expect("json body")
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("http client")
}
