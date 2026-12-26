#![allow(clippy::collapsible_if)]
#![cfg_attr(
    all(windows, feature = "desktop-ui", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use baton::app::AppState;
use baton::config::{APP_VERSION, Config, ENV_CONFIG, ENV_LOG, ENV_PORT, LEGACY_ENV_CONFIG};
use baton::desktop::{
    AutostartSpec, acquire_instance_lock, install_autostart, uninstall_autostart,
};
use baton::server;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[derive(Clone, Copy)]
enum DesktopAction {
    InstallAutostart,
    UninstallAutostart,
}

#[derive(Clone)]
struct Cli {
    config: Option<PathBuf>,
    host: Option<String>,
    port: Option<u16>,
    action: Option<DesktopAction>,
    tray: Option<bool>,
}

fn parse_args(args: &[String]) -> Result<Option<Cli>, String> {
    let mut cli = Cli {
        config: None,
        host: None,
        port: None,
        action: None,
        tray: None,
    };
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--version" | "-V" => {
                println!("baton {APP_VERSION}");
                return Ok(None);
            }
            "--help" | "-h" => {
                print_help();
                return Ok(None);
            }
            "--install-autostart" => {
                if cli.action.is_some() {
                    return Err("choose one desktop autostart action".to_string());
                }
                cli.action = Some(DesktopAction::InstallAutostart);
            }
            "--uninstall-autostart" => {
                if cli.action.is_some() {
                    return Err("choose one desktop autostart action".to_string());
                }
                cli.action = Some(DesktopAction::UninstallAutostart);
            }
            "--tray" => cli.tray = Some(true),
            "--no-tray" => cli.tray = Some(false),
            "--config" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "missing value for --config".to_string())?;
                cli.config = Some(PathBuf::from(value));
            }
            "--host" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "missing value for --host".to_string())?;
                cli.host = Some(value.clone());
            }
            "--port" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "missing value for --port".to_string())?;
                cli.port = Some(
                    value
                        .parse::<u16>()
                        .map_err(|_| "invalid value for --port".to_string())?,
                );
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 1;
    }
    Ok(Some(cli))
}

fn print_help() {
    println!(
        "Baton {APP_VERSION}\n\nUsage: baton [--config <path>] [--host <address>] [--port <port>] [--tray|--no-tray]\n       baton healthcheck\n       baton update check --manifest <path|url> [--output <file>]\n       baton update apply --manifest <path|url> [--install-dir <dir>]\n       baton [--config <path>] --install-autostart | --uninstall-autostart\n\nOptions:\n  --config <path>        Configuration file (default: BATON_CONFIG)\n  --host <address>       Listen address (default: 127.0.0.1)\n  --port <port>          Listen port (default: 8787)\n  --tray / --no-tray     Enable or disable the system tray icon\n  --install-autostart    Enable login autostart for the current user\n  --uninstall-autostart  Remove the login autostart entry\n  --version              Print version\n  --help                 Print help"
    );
}

fn healthcheck() -> bool {
    let port = std::env::var(ENV_PORT)
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .unwrap_or(8787);
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_secs(2)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let request =
        format!("GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut response = String::new();
    if stream.read_to_string(&mut response).is_err() {
        return false;
    }
    let status_ok = response.starts_with("HTTP/1.1 200") || response.starts_with("HTTP/1.0 200");
    status_ok
        && response.contains("\"status\":\"ok\"")
        && response.contains("\"service\":\"baton\"")
}

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("healthcheck") {
        std::process::exit(if healthcheck() { 0 } else { 1 });
    }
    if args.first().map(String::as_str) == Some("update") {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let result = runtime.block_on(async {
            if args.get(1).map(String::as_str) == Some("apply") {
                baton::update_apply::run_cli(&args[1..]).await
            } else {
                baton::update::run_cli(&args[1..]).await
            }
        });
        if let Err(message) = result {
            eprintln!("{message}");
            std::process::exit(64);
        }
        return;
    }
    let filter = std::env::var(ENV_LOG).unwrap_or_else(|_| "info".to_string());
    let _ = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(filter))
        .with_writer(std::io::stderr)
        .json()
        .try_init();
    if let Ok(executable) = std::env::current_exe() {
        if let Some(bin_dir) = executable.parent() {
            if bin_dir.file_name().and_then(|name| name.to_str()) == Some("bin") {
                if let Some(install_dir) = bin_dir.parent() {
                    if install_dir.join(".baton-update-journal.json").exists() {
                        if let Err(error) = baton::update_apply::recover_install(install_dir) {
                            eprintln!("{error}");
                            std::process::exit(65);
                        }
                    }
                }
            }
        }
    }
    let cli = match parse_args(&args) {
        Ok(Some(cli)) => cli,
        Ok(None) => return,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(64);
        }
    };
    let config_path = AppState::resolve_path(cli.config.clone());
    if let Some(action) = cli.action {
        let executable = match std::env::current_exe() {
            Ok(path) => path,
            Err(error) => {
                eprintln!("unable to resolve executable path: {error}");
                std::process::exit(65);
            }
        };
        let result = match action {
            DesktopAction::InstallAutostart => install_autostart(&AutostartSpec {
                executable,
                config: config_path,
            })
            .map(|path| format!("autostart installed: {}", path.display())),
            DesktopAction::UninstallAutostart => uninstall_autostart().map(|path| match path {
                Some(path) => format!("autostart removed: {}", path.display()),
                None => "autostart entry was not installed".to_string(),
            }),
        };
        match result {
            Ok(message) => println!("{message}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let tray_enabled = cli.tray.unwrap_or_else(baton::tray::default_enabled);
    #[cfg(all(
        any(target_os = "windows", target_os = "macos"),
        feature = "desktop-ui"
    ))]
    if tray_enabled {
        let port_slot = Arc::new(AtomicU16::new(0));
        let server_slot = Arc::clone(&port_slot);
        let server_cli = cli;
        let (startup_tx, startup_rx) = std::sync::mpsc::sync_channel(1);
        let server_thread = std::thread::Builder::new()
            .name("baton-server".to_string())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("tokio runtime");
                runtime.block_on(run_server(server_cli, Some(server_slot), Some(startup_tx)));
            })
            .expect("spawn server thread");
        match startup_rx.recv() {
            Ok((port, client_token)) => {
                if let Err(error) = baton::tray::run_native_client(port, &client_token) {
                    eprintln!("{error}");
                    let _ = server_thread.join();
                }
            }
            Err(error) => {
                eprintln!("desktop client startup failed: {error}");
                let _ = server_thread.join();
            }
        }
        return;
    }
    #[cfg(all(
        any(target_os = "windows", target_os = "macos"),
        not(feature = "desktop-ui")
    ))]
    let _ = tray_enabled;
    #[cfg(target_os = "linux")]
    let tray_port = if tray_enabled {
        Some(Arc::new(AtomicU16::new(0)))
    } else {
        None
    };
    #[cfg(not(target_os = "linux"))]
    let tray_port = None;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(run_server(cli, tray_port, None));
}

async fn run_server(
    cli: Cli,
    tray_port: Option<Arc<AtomicU16>>,
    client_startup: Option<std::sync::mpsc::SyncSender<(u16, String)>>,
) {
    #[cfg(not(feature = "desktop-ui"))]
    let _ = client_startup;
    let explicit_config = cli.config.is_some()
        || [ENV_CONFIG, LEGACY_ENV_CONFIG].iter().any(|name| {
            std::env::var(name)
                .ok()
                .is_some_and(|value| !value.trim().is_empty())
        });
    let config_path = AppState::resolve_path(cli.config.clone());
    let configured = config_path.as_ref().is_some_and(|path| path.exists());
    let config = match &config_path {
        Some(path) if path.exists() => match Config::load_from_path(path) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(64);
            }
        },
        Some(path) if explicit_config => {
            eprintln!("CONFIG_READ_FAILED at {}: configuration file not found", path.display());
            std::process::exit(64);
        }
        _ => match Config::default().normalized() {
            Ok(config) => config,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(64);
            }
        },
    };
    let (host, port) = AppState::resolve_listen(&config, cli.host, cli.port);
    let _instance_lock = match acquire_instance_lock(&config.data_dir()) {
        Ok(lock) => lock,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(73);
        }
    };
    let retry_bind = std::env::var("BATON_RESTART").ok().as_deref() == Some("1");
    let mut listener = None;
    for attempt in 0..if retry_bind { 15 } else { 1 } {
        match TcpListener::bind((host.as_str(), port)).await {
            Ok(bound) => {
                listener = Some(bound);
                break;
            }
            Err(_) if retry_bind && attempt < 14 => {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            Err(error) => {
                eprintln!("unable to bind {host}:{port}: {error}");
                std::process::exit(65);
            }
        }
    }
    let listener = listener.expect("listener bound");
    let actual_port = match listener.local_addr() {
        Ok(address) => address.port(),
        Err(error) => {
            eprintln!("unable to read listener address: {error}");
            std::process::exit(65);
        }
    };
    if let Some(slot) = &tray_port {
        slot.store(actual_port, Ordering::SeqCst);
        #[cfg(target_os = "linux")]
        {
            #[cfg(not(feature = "desktop-ui"))]
            if let Err(error) = baton::tray::spawn_tray(Arc::clone(slot)).await {
                tracing::warn!(%error, "system tray unavailable");
            }
        }
    }
    let state = match AppState::build(config, config_path, configured, host.clone(), actual_port) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(64);
        }
    };
    #[cfg(feature = "desktop-ui")]
    if let Some(startup) = client_startup {
        let _ = startup.send((actual_port, state.client_token.clone()));
    }
    #[cfg(all(target_os = "linux", feature = "desktop-ui"))]
    if let Some(slot) = &tray_port {
        match baton::desktop_ui::spawn(actual_port, state.client_token.clone()) {
            Ok(proxy) => match baton::tray::spawn_tray(Arc::clone(slot), proxy.clone()).await {
                Ok(()) => {
                    let _ = proxy.send_event(baton::desktop_ui::ClientEvent::TrayAvailable(true));
                }
                Err(error) => tracing::warn!(%error, "system tray unavailable"),
            },
            Err(error) => tracing::warn!(%error, "Baton client window unavailable"),
        }
    }
    println!("Baton listening on http://{host}:{actual_port}");
    tracing::info!(host = %host, port = actual_port, configured, version = APP_VERSION, "baton listening");
    if let Err(error) = server::serve(listener, state).await {
        eprintln!("server error: {error}");
        std::process::exit(1);
    }
}
