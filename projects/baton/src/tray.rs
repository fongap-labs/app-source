#[cfg(target_os = "linux")]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicU16;
#[cfg(all(target_os = "linux", not(feature = "desktop-ui")))]
use std::sync::atomic::Ordering;

pub fn default_enabled() -> bool {
    if let Ok(value) = std::env::var("BATON_TRAY") {
        let lowered = value.trim().to_ascii_lowercase();
        if matches!(lowered.as_str(), "0" | "false" | "off" | "no") {
            return false;
        }
        if matches!(lowered.as_str(), "1" | "true" | "on" | "yes") {
            return true;
        }
    }
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

#[cfg(all(target_os = "linux", not(feature = "desktop-ui")))]
fn console_url(port: u16) -> String {
    let port = if port == 0 { 8787 } else { port };
    format!("http://127.0.0.1:{port}/")
}

#[cfg(all(target_os = "linux", not(feature = "desktop-ui")))]
fn open_console(port: u16) {
    let _ = std::process::Command::new("xdg-open")
        .arg(console_url(port))
        .spawn();
}

#[cfg(all(
    any(target_os = "windows", target_os = "macos"),
    feature = "desktop-ui"
))]
pub fn run_native_client(port: u16, client_token: &str) -> Result<(), String> {
    crate::desktop_ui::run_with_tray(port, client_token)
}

#[cfg(all(target_os = "linux", not(feature = "desktop-ui")))]
pub async fn spawn_tray(port: Arc<AtomicU16>) -> Result<(), String> {
    use ksni::Tray as TrayTrait;
    use ksni::TrayMethods;
    use ksni::menu::{MenuItem as KsniMenuItem, StandardItem};

    #[derive(Debug)]
    struct BatonTray {
        port: Arc<AtomicU16>,
    }

    impl TrayTrait for BatonTray {
        fn id(&self) -> String {
            "baton".to_string()
        }

        fn title(&self) -> String {
            "Baton gateway".to_string()
        }

        fn icon_name(&self) -> String {
            "network-server".to_string()
        }

        fn menu(&self) -> Vec<KsniMenuItem<Self>> {
            vec![
                StandardItem {
                    label: "Open Baton console".to_string(),
                    activate: Box::new(|this: &mut Self, _| {
                        open_console(this.port.load(Ordering::SeqCst));
                    }),
                    ..Default::default()
                }
                .into(),
                KsniMenuItem::Separator,
                StandardItem {
                    label: "Quit Baton".to_string(),
                    activate: Box::new(|_, _| std::process::exit(0)),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    let handle = BatonTray { port }
        .spawn()
        .await
        .map_err(|error| format!("unable to register system tray: {error}"))?;
    tokio::spawn(async move {
        let _handle = handle;
        std::future::pending::<()>().await;
    });
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "desktop-ui"))]
pub async fn spawn_tray(
    port: Arc<AtomicU16>,
    proxy: tao_linux::event_loop::EventLoopProxy<crate::desktop_ui::ClientEvent>,
) -> Result<(), String> {
    use ksni::Tray as TrayTrait;
    use ksni::TrayMethods;
    use ksni::menu::{MenuItem as KsniMenuItem, StandardItem};

    #[derive(Debug)]
    struct BatonTray {
        proxy: tao_linux::event_loop::EventLoopProxy<crate::desktop_ui::ClientEvent>,
    }

    impl TrayTrait for BatonTray {
        fn id(&self) -> String {
            "baton".to_string()
        }

        fn title(&self) -> String {
            "Baton".to_string()
        }

        fn icon_name(&self) -> String {
            String::new()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let Ok(mut data) = crate::desktop_ui::icon_rgba() else {
                return Vec::new();
            };
            for pixel in data.chunks_exact_mut(4) {
                pixel.rotate_right(1);
            }
            vec![ksni::Icon {
                width: 32,
                height: 32,
                data,
            }]
        }

        fn menu(&self) -> Vec<KsniMenuItem<Self>> {
            let open_proxy = self.proxy.clone();
            let quit_proxy = self.proxy.clone();
            vec![
                StandardItem {
                    label: "Open Baton".to_string(),
                    activate: Box::new(move |_, _| {
                        let _ = open_proxy.send_event(crate::desktop_ui::ClientEvent::Show);
                    }),
                    ..Default::default()
                }
                .into(),
                KsniMenuItem::Separator,
                StandardItem {
                    label: "Quit Baton".to_string(),
                    activate: Box::new(move |_, _| {
                        let _ = quit_proxy.send_event(crate::desktop_ui::ClientEvent::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    let handle = BatonTray { proxy }
        .spawn()
        .await
        .map_err(|error| format!("unable to register system tray: {error}"))?;
    tokio::spawn(async move {
        let _handle = handle;
        std::future::pending::<()>().await;
    });
    let _ = port;
    Ok(())
}
