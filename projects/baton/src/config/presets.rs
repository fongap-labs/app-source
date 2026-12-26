use crate::config::Protocol;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetProvider {
    pub id: &'static str,
    pub name: &'static str,
    pub protocol: Protocol,
    pub base_url: &'static str,
    pub models: &'static [&'static str],
    pub default_model: Option<&'static str>,
    pub key_name: &'static str,
    pub docs_url: Option<&'static str>,
}

pub fn presets() -> Vec<PresetProvider> {
    vec![
        PresetProvider {
            id: "openai",
            name: "OpenAI",
            protocol: Protocol::Openai,
            base_url: "https://api.openai.com/v1",
            models: &["gpt-4o-mini", "gpt-4o", "gpt-4.1-mini"],
            default_model: Some("gpt-4o-mini"),
            key_name: "OPENAI_API_KEY",
            docs_url: Some("https://platform.openai.com/docs/api-reference"),
        },
        PresetProvider {
            id: "anthropic",
            name: "Anthropic",
            protocol: Protocol::Anthropic,
            base_url: "https://api.anthropic.com",
            models: &["claude-3-5-haiku-latest", "claude-sonnet-4-5"],
            default_model: Some("claude-3-5-haiku-latest"),
            key_name: "ANTHROPIC_API_KEY",
            docs_url: Some("https://docs.anthropic.com/en/api/messages"),
        },
        PresetProvider {
            id: "gemini",
            name: "Google Gemini",
            protocol: Protocol::Gemini,
            base_url: "https://generativelanguage.googleapis.com",
            models: &["gemini-2.0-flash", "gemini-2.5-flash"],
            default_model: Some("gemini-2.0-flash"),
            key_name: "GEMINI_API_KEY",
            docs_url: Some("https://ai.google.dev/gemini-api/docs"),
        },
        PresetProvider {
            id: "deepseek",
            name: "DeepSeek",
            protocol: Protocol::Openai,
            base_url: "https://api.deepseek.com/v1",
            models: &["deepseek-chat", "deepseek-reasoner"],
            default_model: Some("deepseek-chat"),
            key_name: "DEEPSEEK_API_KEY",
            docs_url: Some("https://api-docs.deepseek.com"),
        },
        PresetProvider {
            id: "openrouter",
            name: "OpenRouter",
            protocol: Protocol::Openai,
            base_url: "https://openrouter.ai/api/v1",
            models: &["openai/gpt-4o-mini", "anthropic/claude-3.5-haiku"],
            default_model: Some("openai/gpt-4o-mini"),
            key_name: "OPENROUTER_API_KEY",
            docs_url: Some("https://openrouter.ai/docs/api-reference"),
        },
        PresetProvider {
            id: "openai-compatible",
            name: "OpenAI Compatible",
            protocol: Protocol::Openai,
            base_url: "",
            models: &[],
            default_model: None,
            key_name: "OPENAI_API_KEY",
            docs_url: None,
        },
        PresetProvider {
            id: "anthropic-compatible",
            name: "Anthropic Compatible",
            protocol: Protocol::Anthropic,
            base_url: "",
            models: &[],
            default_model: None,
            key_name: "ANTHROPIC_API_KEY",
            docs_url: None,
        },
        PresetProvider {
            id: "custom",
            name: "Custom",
            protocol: Protocol::Openai,
            base_url: "",
            models: &[],
            default_model: None,
            key_name: "CUSTOM_API_KEY",
            docs_url: None,
        },
    ]
}

pub fn find(id: &str) -> Option<PresetProvider> {
    presets().into_iter().find(|preset| preset.id == id)
}
