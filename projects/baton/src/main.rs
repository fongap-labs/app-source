#![allow(clippy::collapsible_if)]

use baton::app::AppState;
use baton::config::{APP_VERSION, Config, ENV_LOG, ENV_PORT};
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

struct Cli {
    config: Option<PathBuf>,
    host: Option<String>,
    port: Option<u16>,
    action: Option<DesktopAction>,
}

fn parse_args(args: &[String]) -> Result<Option<Cli>, String> {
    let mut cli = Cli {
        config: None,
        host: None,
        port: None,
        action: None,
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
        "Baton {APP_VERSION}\n\nUsage: baton [--config <path>] [--host <address>] [--port <port>]\n       baton healthcheck\n       baton update check --manifest <path|url> [--output <file>]
       baton update apply --manifest <path|url> [--install-dir <dir>]\n       baton [--config <path>] --install-autostart | --uninstall-autostart\n\nOptions:\n  --config <path>        Configuration file (default: BATON_CONFIG)\n  --host <address>       Listen address (default: 127.0.0.1)\n  --port <port>          Listen port (default: 8787)\n  --install-autostart    Enable login autostart for the current user\n  --uninstall-autostart  Remove the login autostart entry\n  --version              Print version\n  --help                 Print help"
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

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("healthcheck") {
        std::process::exit(if healthcheck() { 0 } else { 1 });
    }
    if args.first().map(String::as_str) == Some("update") {
        let result = if args.get(1).map(String::as_str) == Some("apply") {
            baton::update_apply::run_cli(&args[1..]).await
        } else {
            baton::update::run_cli(&args[1..]).await
        };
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
    let config_path = AppState::resolve_path(cli.config);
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
    let configured = config_path.is_some();
    let config = match &config_path {
        Some(path) => match Config::load_from_path(path) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(64);
            }
        },
        None => match Config::default().normalized() {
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
    let listener = match TcpListener::bind((host.as_str(), port)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("unable to bind {host}:{port}: {error}");
            std::process::exit(65);
        }
    };
    let actual_port = match listener.local_addr() {
        Ok(address) => address.port(),
        Err(error) => {
            eprintln!("unable to read listener address: {error}");
            std::process::exit(65);
        }
    };
    let state = match AppState::build(config, config_path, configured, host.clone(), actual_port) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(64);
        }
    };
    println!("Baton listening on http://{host}:{actual_port}");
    tracing::info!(host = %host, port = actual_port, configured, version = APP_VERSION, "baton listening");
    if let Err(error) = server::serve(listener, state).await {
        eprintln!("server error: {error}");
        std::process::exit(1);
    }
}
