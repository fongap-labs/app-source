use std::sync::mpsc;
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Icon, Window, WindowBuilder};
use wry::{WebView, WebViewBuilder};

const ICON_SIZE: u32 = 32;

pub(crate) fn icon_rgba() -> Result<Vec<u8>, String> {
    let svg = include_bytes!("../web/dist/icon.svg");
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg, &options)
        .map_err(|error| format!("unable to parse Baton icon: {error}"))?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(ICON_SIZE, ICON_SIZE)
        .ok_or_else(|| "unable to allocate Baton icon pixels".to_string())?;
    let scale = ICON_SIZE as f32 / tree.size().width().max(tree.size().height());
    let x = (ICON_SIZE as f32 - tree.size().width() * scale) / 2.0;
    let y = (ICON_SIZE as f32 - tree.size().height() * scale) / 2.0;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(x, y),
        &mut pixmap.as_mut(),
    );
    let mut rgba = pixmap.take();
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::{ICON_SIZE, icon_rgba};

    #[test]
    fn desktop_icon_renders_the_baton_svg_asset() {
        let rgba = icon_rgba().expect("Baton SVG icon should render");
        assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert!(rgba.chunks_exact(4).any(|pixel| pixel[3] == 0));
        assert!(rgba.chunks_exact(4).any(|pixel| pixel[3] == 255));
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ClientEvent {
    Show,
    Quit,
    TrayAvailable(bool),
}

fn desktop_window_size() -> Result<(f64, f64, f64, f64), String> {
    let tokens: serde_json::Value = serde_json::from_str(include_str!("../web/design/tokens.json"))
        .map_err(|error| format!("invalid desktop window design tokens: {error}"))?;
    let read_dimension = |name: &str| {
        tokens["component"][name]
            .as_str()
            .and_then(|value| value.strip_suffix("px"))
            .and_then(|value| value.parse::<f64>().ok())
            .ok_or_else(|| format!("missing desktop window token: {name}"))
    };
    let dimensions = (
        read_dimension("desktopWindowWidth")?,
        read_dimension("desktopWindowHeight")?,
        read_dimension("desktopWindowMinWidth")?,
        read_dimension("desktopWindowMinHeight")?,
    );
    if dimensions.0 <= 0.0
        || dimensions.1 <= 0.0
        || dimensions.2 <= 0.0
        || dimensions.3 <= 0.0
        || dimensions.2 > dimensions.0
        || dimensions.3 > dimensions.1
    {
        return Err("invalid desktop window size design tokens".to_string());
    }
    Ok(dimensions)
}

pub fn create_window(
    target: &EventLoopWindowTarget<ClientEvent>,
    port: u16,
    client_token: &str,
) -> Result<(Window, WebView), String> {
    let app_url = format!("http://127.0.0.1:{port}/?client_token={client_token}");
    let (width, height, min_width, min_height) = desktop_window_size()?;
    let icon = Icon::from_rgba(icon_rgba()?, ICON_SIZE, ICON_SIZE)
        .map_err(|error| format!("unable to create Baton window icon: {error}"))?;
    let window = WindowBuilder::new()
        .with_title("Baton")
        .with_window_icon(Some(icon))
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(min_width, min_height))
        .build(target)
        .map_err(|error| format!("unable to create Baton client window: {error}"))?;
    let builder = WebViewBuilder::new()
        .with_url(&app_url)
        .with_navigation_handler(move |url| url.starts_with(&app_url));

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder
            .build_gtk(window.gtk_window())
            .map_err(|error| format!("unable to create Baton client view: {error}"))?
    };

    #[cfg(not(target_os = "linux"))]
    let webview = builder
        .build(&window)
        .map_err(|error| format!("unable to create Baton client view: {error}"))?;

    Ok((window, webview))
}

pub fn spawn(port: u16, client_token: String) -> Result<EventLoopProxy<ClientEvent>, String> {
    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("baton-client-window".to_string())
        .spawn(move || {
            let event_loop = EventLoopBuilder::<ClientEvent>::with_user_event().build();
            let proxy = event_loop.create_proxy();
            let (window, webview) = match create_window(&event_loop, port, &client_token) {
                Ok(result) => result,
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            window.set_visible(true);
            if ready_tx.send(Ok(proxy)).is_err() {
                return;
            }
            let mut tray_available = false;
            event_loop.run(move |event, _, control_flow| {
                *control_flow = ControlFlow::Wait;
                match event {
                    Event::WindowEvent {
                        event: WindowEvent::CloseRequested,
                        ..
                    } if tray_available => window.set_visible(false),
                    Event::WindowEvent {
                        event: WindowEvent::CloseRequested,
                        ..
                    } => std::process::exit(0),
                    Event::UserEvent(ClientEvent::Show) => {
                        window.set_visible(true);
                        window.set_focus();
                    }
                    Event::UserEvent(ClientEvent::Quit) => std::process::exit(0),
                    Event::UserEvent(ClientEvent::TrayAvailable(available)) => {
                        tray_available = available;
                    }
                    _ => {
                        let _ = &webview;
                    }
                }
            });
        })
        .map_err(|error| format!("unable to start Baton client window: {error}"))?;
    ready_rx
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| "Baton client window did not start in time".to_string())?
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn run_with_tray(port: u16, client_token: &str) -> Result<(), String> {
    use tray_icon::TrayIconBuilder;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};

    let event_loop = EventLoopBuilder::<ClientEvent>::with_user_event().build();
    let menu = Menu::new();
    let open_item = MenuItem::new("Open Baton", true, None);
    let quit_item = MenuItem::new("Quit Baton", true, None);
    let open_id = open_item.id().clone();
    let quit_id = quit_item.id().clone();
    let menu_proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event| {
        if event.id == open_id {
            let _ = menu_proxy.send_event(ClientEvent::Show);
        } else if event.id == quit_id {
            let _ = menu_proxy.send_event(ClientEvent::Quit);
        }
    })));
    menu.append_items(&[&open_item, &PredefinedMenuItem::separator(), &quit_item])
        .map_err(|error| format!("unable to build tray menu: {error}"))?;
    let (window, webview) = create_window(&event_loop, port, client_token)?;
    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Baton")
        .with_icon(
            tray_icon::Icon::from_rgba(icon_rgba()?, ICON_SIZE, ICON_SIZE)
                .map_err(|error| format!("unable to create tray icon: {error}"))?,
        )
        .build();
    let tray_available = tray_icon.is_ok();
    if let Err(error) = &tray_icon {
        eprintln!("unable to create system tray: {error}");
    }
    let _tray_icon = tray_icon.ok();
    let _webview = webview;
    event_loop.run(move |event, _, control_flow| {
        let _ = &_webview;
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } if tray_available => window.set_visible(false),
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => std::process::exit(0),
            Event::UserEvent(ClientEvent::Show) => {
                window.set_visible(true);
                window.set_focus();
            }
            Event::UserEvent(ClientEvent::Quit) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::NewEvents(StartCause::Init) => window.set_visible(true),
            _ => {}
        }
    })
}
