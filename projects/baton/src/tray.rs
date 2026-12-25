use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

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

fn console_url(port: u16) -> String {
    let port = if port == 0 { 8787 } else { port };
    format!("http://127.0.0.1:{port}/")
}

#[cfg(target_os = "linux")]
fn open_console(port: u16) {
    let _ = std::process::Command::new("xdg-open")
        .arg(console_url(port))
        .spawn();
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn open_console(port: u16) {
    let url = console_url(port);
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", &url])
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(&url).spawn();
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn icon_rgba() -> Vec<u8> {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let index = (y * size + x) * 4;
            let inside = x >= 2 && y >= 2 && x < 30 && y < 30;
            if !inside {
                continue;
            }
            let white = (9..=22).contains(&y)
                && (((10..=12).contains(&x) && (8..=23).contains(&y))
                    || ((10..=18).contains(&x)
                        && ((8..=10).contains(&y)
                            || (14..=16).contains(&y)
                            || (21..=23).contains(&y)))
                    || ((17..=19).contains(&x)
                        && ((8..=15).contains(&y) || (16..=23).contains(&y))));
            let (red, green, blue) = if white { (255, 255, 255) } else { (0, 90, 156) };
            rgba[index] = red;
            rgba[index + 1] = green;
            rgba[index + 2] = blue;
            rgba[index + 3] = 255;
        }
    }
    rgba
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn run_native_tray(port: Arc<AtomicU16>) -> Result<(), String> {
    use tao::event::Event;
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tray_icon::TrayIconBuilder;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};

    enum UserEvent {
        Menu(MenuEvent),
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let menu_proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = menu_proxy.send_event(UserEvent::Menu(event));
    })));
    let menu = Menu::new();
    let status_item = MenuItem::new("Baton gateway", false, None);
    let open_item = MenuItem::new("Open Baton console", true, None);
    let quit_item = MenuItem::new("Quit Baton", true, None);
    menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &open_item,
        &quit_item,
    ])
    .map_err(|error| format!("unable to build tray menu: {error}"))?;
    let mut tray_icon: Option<tray_icon::TrayIcon> = None;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(tao::event::StartCause::Init) => {
                let icon = match tray_icon::Icon::from_rgba(icon_rgba(), 32, 32) {
                    Ok(icon) => icon,
                    Err(error) => {
                        eprintln!("unable to create tray icon: {error}");
                        return;
                    }
                };
                match TrayIconBuilder::new()
                    .with_menu(Box::new(menu.clone()))
                    .with_tooltip("Baton gateway")
                    .with_icon(icon)
                    .build()
                {
                    Ok(icon) => tray_icon = Some(icon),
                    Err(error) => {
                        eprintln!("unable to create system tray: {error}");
                    }
                }
            }
            Event::UserEvent(UserEvent::Menu(event)) => {
                if event.id == open_item.id() {
                    open_console(port.load(Ordering::SeqCst));
                } else if event.id == quit_item.id() {
                    drop(tray_icon.take());
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    });
}

#[cfg(target_os = "linux")]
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
