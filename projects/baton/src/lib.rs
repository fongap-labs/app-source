#![allow(clippy::collapsible_if)]

pub mod app;
pub mod config;
pub mod core;
pub mod desktop;
#[cfg(feature = "desktop-ui")]
pub mod desktop_ui;
pub mod forward;
pub mod privacy;
pub mod server;
pub mod storage;
pub mod tray;
pub mod update;
pub mod update_apply;
