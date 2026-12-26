use crate::app::AppState;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

pub fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    let key = path.trim_start_matches('/');
    let lookup = if key.is_empty() { "index.html" } else { key };
    ASSETS
        .iter()
        .find(|(name, _, _)| *name == format!("/{lookup}"))
        .map(|(_, bytes, content_type)| (*bytes, *content_type))
}

pub fn index_html() -> Option<(&'static [u8], &'static str)> {
    asset("index.html")
}

pub fn icon() -> Option<(&'static [u8], &'static str)> {
    asset("icon.svg")
}

pub fn state_summary(state: &AppState) -> serde_json::Value {
    serde_json::json!({
        "asset_count": ASSETS.len(),
        "configured": state.is_configured(),
    })
}
