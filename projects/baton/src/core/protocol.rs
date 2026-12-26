use crate::config::Protocol;
use crate::storage::now_millis;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;

const DEFAULT_ANTHROPIC_MAX_TOKENS: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError {
    pub code: &'static str,
    pub message: String,
    pub params: BTreeMap<String, String>,
}

impl ProtocolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            params: BTreeMap::new(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_REQUEST", message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED_FEATURE", message)
    }

    pub fn upstream(message: impl Into<String>) -> Self {
        Self::new("INVALID_UPSTREAM_RESPONSE", message)
    }

    pub fn with_param(mut self, key: &str, value: impl Into<String>) -> Self {
        self.params.insert(key.to_string(), value.into());
        self
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CanonicalRequest {
    pub model: String,
    pub system: Vec<String>,
    pub messages: Vec<CanonicalMessage>,
    pub tools: Vec<CanonicalTool>,
    pub tool_choice: Option<CanonicalToolChoice>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub stop: Vec<String>,
    pub stream: bool,
    pub response_format: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CanonicalMessage {
    pub role: MessageRole,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Part {
    Text {
        text: String,
    },
    Image {
        media_type: String,
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        name: Option<String>,
        content: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CanonicalTool {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum CanonicalToolChoice {
    Auto,
    Required,
    None,
    Tool { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CanonicalResponse {
    pub id: Option<String>,
    pub model: Option<String>,
    pub content: Vec<ResponsePart>,
    pub stop_reason: StopReason,
    pub usage: TokenUsage,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResponsePart {
    Text {
        text: String,
    },
    Reasoning {
        text: String,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "reason", content = "detail", rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    ToolUse,
    StopSequence,
    Safety,
    ContentFilter,
    Other(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl TokenUsage {
    pub fn total(self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    pub fn merge_max(&mut self, other: TokenUsage) {
        if other.input_tokens > self.input_tokens {
            self.input_tokens = other.input_tokens;
        }
        if other.output_tokens > self.output_tokens {
            self.output_tokens = other.output_tokens;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestMeta {
    pub model: String,
    pub stream: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ParseOptions<'a> {
    pub model_hint: Option<&'a str>,
    pub stream_hint: Option<bool>,
}

pub fn inspect_responses_request(body: &Value) -> Result<RequestMeta, ProtocolError> {
    let object = require_object(body, "body")?;
    let model = require_non_empty_string(object, "model", "body.model")?;
    if !object.contains_key("input") {
        return Err(ProtocolError::invalid("input must be provided"));
    }
    let stream = object.get("stream").and_then(|entry| entry.as_bool()).unwrap_or(false);
    Ok(RequestMeta { model, stream })
}

pub fn inspect_request(
    protocol: Protocol,
    body: &Value,
    options: ParseOptions<'_>,
) -> Result<RequestMeta, ProtocolError> {
    let object = require_object(body, "body")?;
    match protocol {
        Protocol::Openai => {
            let model = require_non_empty_string(object, "model", "body.model")?;
            let messages = object
                .get("messages")
                .and_then(|entry| entry.as_array())
                .ok_or_else(|| ProtocolError::invalid("messages must be an array"))?;
            if messages.is_empty() {
                return Err(ProtocolError::invalid("messages must not be empty"));
            }
            let stream = options
                .stream_hint
                .or_else(|| object.get("stream").and_then(|entry| entry.as_bool()))
                .unwrap_or(false);
            Ok(RequestMeta { model, stream })
        }
        Protocol::Anthropic => {
            let model = require_non_empty_string(object, "model", "body.model")?;
            let messages = object
                .get("messages")
                .and_then(|entry| entry.as_array())
                .ok_or_else(|| ProtocolError::invalid("messages must be an array"))?;
            if messages.is_empty() {
                return Err(ProtocolError::invalid("messages must not be empty"));
            }
            if !object.contains_key("max_tokens") {
                return Err(ProtocolError::invalid("max_tokens is required"));
            }
            let stream = options
                .stream_hint
                .or_else(|| object.get("stream").and_then(|entry| entry.as_bool()))
                .unwrap_or(false);
            Ok(RequestMeta { model, stream })
        }
        Protocol::Gemini => {
            let model = options
                .model_hint
                .filter(|entry| !entry.trim().is_empty())
                .ok_or_else(|| ProtocolError::invalid("model is missing from request path"))?;
            let contents = object
                .get("contents")
                .and_then(|entry| entry.as_array())
                .ok_or_else(|| ProtocolError::invalid("contents must be an array"))?;
            if contents.is_empty() {
                return Err(ProtocolError::invalid("contents must not be empty"));
            }
            let stream = options.stream_hint.unwrap_or(false);
            Ok(RequestMeta {
                model: model.to_string(),
                stream,
            })
        }
    }
}

pub fn parse_request(
    protocol: Protocol,
    body: &Value,
    options: ParseOptions<'_>,
) -> Result<CanonicalRequest, ProtocolError> {
    let object = require_object(body, "body")?;
    match protocol {
        Protocol::Openai => parse_openai_request(object, options),
        Protocol::Anthropic => parse_anthropic_request(object, options),
        Protocol::Gemini => parse_gemini_request(object, options),
    }
}

fn parse_openai_request(
    object: &Map<String, Value>,
    options: ParseOptions<'_>,
) -> Result<CanonicalRequest, ProtocolError> {
    reject_unknown(
        object,
        &[
            "model",
            "messages",
            "stream",
            "temperature",
            "top_p",
            "max_tokens",
            "max_completion_tokens",
            "stop",
            "tools",
            "tool_choice",
            "response_format",
        ],
        "body",
    )?;
    let model = require_non_empty_string(object, "model", "body.model")?;
    let stream = options
        .stream_hint
        .or_else(|| object.get("stream").and_then(|entry| entry.as_bool()))
        .unwrap_or(false);
    let response_format = parse_openai_response_format(object.get("response_format"))?;
    let max_tokens = optional_u32(object, "max_tokens", "body.max_tokens")?.or(optional_u32(
        object,
        "max_completion_tokens",
        "body.max_completion_tokens",
    )?);
    let temperature = optional_f64(object, "temperature", "body.temperature")?;
    let top_p = optional_f64(object, "top_p", "body.top_p")?;
    let stop = parse_stop(object.get("stop"), "body.stop")?;
    let mut system = Vec::new();
    let mut messages = Vec::new();
    let mut tool_names: HashMap<String, String> = HashMap::new();
    let raw_messages = object
        .get("messages")
        .and_then(|entry| entry.as_array())
        .ok_or_else(|| ProtocolError::invalid("messages must be an array"))?;
    if raw_messages.is_empty() {
        return Err(ProtocolError::invalid("messages must not be empty"));
    }
    for (index, raw_message) in raw_messages.iter().enumerate() {
        let path = format!("messages[{index}]");
        let message = require_object(raw_message, &path)?;
        let role = require_non_empty_string(message, "role", &format!("{path}.role"))?;
        match role.as_str() {
            "system" | "developer" => {
                let text = openai_content_text(message.get("content"), &format!("{path}.content"))?;
                if !text.is_empty() {
                    system.push(text);
                }
            }
            "user" => {
                let parts = parse_openai_content(
                    message.get("content"),
                    &format!("{path}.content"),
                    false,
                )?;
                messages.push(CanonicalMessage {
                    role: MessageRole::User,
                    parts,
                });
            }
            "assistant" => {
                let mut parts = Vec::new();
                let content = message.get("content");
                if let Some(content) = content {
                    if !content.is_null() {
                        parts.extend(parse_openai_content(
                            Some(content),
                            &format!("{path}.content"),
                            true,
                        )?);
                    }
                }
                if let Some(tool_calls) = message.get("tool_calls") {
                    let calls = tool_calls.as_array().ok_or_else(|| {
                        ProtocolError::invalid(format!("{path}.tool_calls must be an array"))
                    })?;
                    for (call_index, call) in calls.iter().enumerate() {
                        let call_path = format!("{path}.tool_calls[{call_index}]");
                        let call_object = require_object(call, &call_path)?;
                        let kind = call_object
                            .get("type")
                            .and_then(|entry| entry.as_str())
                            .unwrap_or("function");
                        if kind != "function" {
                            return Err(ProtocolError::unsupported(format!(
                                "{call_path}.type is not supported"
                            )));
                        }
                        let id = require_non_empty_string(
                            call_object,
                            "id",
                            &format!("{call_path}.id"),
                        )?;
                        let function = call_object.get("function").ok_or_else(|| {
                            ProtocolError::invalid(format!("{call_path}.function is required"))
                        })?;
                        let function = require_object(function, &format!("{call_path}.function"))?;
                        let name = require_non_empty_string(
                            function,
                            "name",
                            &format!("{call_path}.function.name"),
                        )?;
                        let arguments_raw = require_non_empty_string(
                            function,
                            "arguments",
                            &format!("{call_path}.function.arguments"),
                        )?;
                        let arguments: Value =
                            serde_json::from_str(&arguments_raw).map_err(|_| {
                                ProtocolError::invalid(format!(
                                    "{call_path}.function.arguments is not valid JSON"
                                ))
                            })?;
                        if !arguments.is_object() {
                            return Err(ProtocolError::invalid(format!(
                                "{call_path}.function.arguments must be a JSON object"
                            )));
                        }
                        tool_names.insert(id.clone(), name.clone());
                        parts.push(Part::ToolUse {
                            id,
                            name,
                            input: arguments,
                        });
                    }
                }
                if parts.is_empty() {
                    return Err(ProtocolError::invalid(format!("{path} has no content")));
                }
                messages.push(CanonicalMessage {
                    role: MessageRole::Assistant,
                    parts,
                });
            }
            "tool" => {
                let tool_use_id = require_non_empty_string(
                    message,
                    "tool_call_id",
                    &format!("{path}.tool_call_id"),
                )?;
                let name = message
                    .get("name")
                    .and_then(|entry| entry.as_str())
                    .map(ToString::to_string)
                    .or_else(|| tool_names.get(&tool_use_id).cloned());
                let text = openai_content_text(message.get("content"), &format!("{path}.content"))?;
                messages.push(CanonicalMessage {
                    role: MessageRole::User,
                    parts: vec![Part::ToolResult {
                        tool_use_id,
                        name,
                        content: text,
                        is_error: false,
                    }],
                });
            }
            _ => {
                return Err(ProtocolError::unsupported(format!(
                    "{path}.role is not supported"
                )));
            }
        }
    }
    let tools = parse_openai_tools(object.get("tools"))?;
    let tool_choice = parse_openai_tool_choice(object.get("tool_choice"))?;
    Ok(CanonicalRequest {
        model,
        system,
        messages,
        tools,
        tool_choice,
        max_tokens,
        temperature,
        top_p,
        stop,
        stream,
        response_format,
    })
}

fn parse_openai_response_format(value: Option<&Value>) -> Result<Option<Value>, ProtocolError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let object = require_object(value, "response_format")?;
    let kind = require_non_empty_string(object, "type", "response_format.type")?;
    match kind.as_str() {
        "text" => Ok(None),
        "json_object" => Ok(Some(json!({"type":"json_object"}))),
        "json_schema" => {
            let schema = object
                .get("json_schema")
                .ok_or_else(|| ProtocolError::invalid("response_format.json_schema is required"))?;
            let schema = require_object(schema, "response_format.json_schema")?;
            require_non_empty_string(schema, "name", "response_format.json_schema.name")?;
            let inner = schema.get("schema").ok_or_else(|| {
                ProtocolError::invalid("response_format.json_schema.schema is required")
            })?;
            if !inner.is_object() {
                return Err(ProtocolError::invalid(
                    "response_format.json_schema.schema must be an object",
                ));
            }
            Ok(Some(json!({
                "type": "json_schema",
                "json_schema": {"schema": inner},
            })))
        }
        _ => Err(ProtocolError::unsupported(
            "response_format.type is not supported",
        )),
    }
}

fn openai_content_text(value: Option<&Value>, path: &str) -> Result<String, ProtocolError> {
    let Some(value) = value else {
        return Err(ProtocolError::invalid(format!("{path} is required")));
    };
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Array(parts) => {
            let mut text = String::new();
            for part in parts {
                let object = require_object(part, path)?;
                let kind = require_non_empty_string(object, "type", path)?;
                if kind != "text" {
                    return Err(ProtocolError::unsupported(format!(
                        "{path} only supports text"
                    )));
                }
                text.push_str(&require_non_empty_string(object, "text", path)?);
            }
            Ok(text)
        }
        _ => Err(ProtocolError::invalid(format!(
            "{path} must be a string or array"
        ))),
    }
}

fn parse_openai_content(
    value: Option<&Value>,
    path: &str,
    assistant: bool,
) -> Result<Vec<Part>, ProtocolError> {
    let Some(value) = value else {
        return Err(ProtocolError::invalid(format!("{path} is required")));
    };
    match value {
        Value::String(text) => Ok(vec![Part::Text { text: text.clone() }]),
        Value::Array(items) => {
            let mut parts = Vec::new();
            for (index, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{index}]");
                let object = require_object(item, &item_path)?;
                let kind = require_non_empty_string(object, "type", &format!("{item_path}.type"))?;
                match kind.as_str() {
                    "text" => {
                        let text =
                            require_non_empty_string(object, "text", &format!("{item_path}.text"))?;
                        parts.push(Part::Text { text });
                    }
                    "image_url" if !assistant => {
                        let image = object.get("image_url").ok_or_else(|| {
                            ProtocolError::invalid(format!("{item_path}.image_url is required"))
                        })?;
                        let image = require_object(image, &format!("{item_path}.image_url"))?;
                        let url = require_non_empty_string(
                            image,
                            "url",
                            &format!("{item_path}.image_url.url"),
                        )?;
                        let (media_type, data) =
                            parse_data_url(&url, &format!("{item_path}.image_url.url"))?;
                        parts.push(Part::Image { media_type, data });
                    }
                    _ if assistant && kind == "image_url" => {
                        return Err(ProtocolError::unsupported(format!(
                            "{item_path}.type is not supported for assistant"
                        )));
                    }
                    _ => {
                        return Err(ProtocolError::unsupported(format!(
                            "{item_path}.type is not supported"
                        )));
                    }
                }
            }
            Ok(parts)
        }
        _ => Err(ProtocolError::invalid(format!(
            "{path} must be a string or array"
        ))),
    }
}

fn parse_data_url(url: &str, path: &str) -> Result<(String, String), ProtocolError> {
    let Some(rest) = url.strip_prefix("data:") else {
        return Err(ProtocolError::unsupported(format!(
            "{path} must be a base64 data URL"
        )));
    };
    let Some((meta, data)) = rest.split_once(',') else {
        return Err(ProtocolError::invalid(format!(
            "{path} is not a valid data URL"
        )));
    };
    let Some(media_type) = meta.strip_suffix(";base64") else {
        return Err(ProtocolError::unsupported(format!(
            "{path} must be base64 encoded"
        )));
    };
    if media_type.is_empty() || data.is_empty() {
        return Err(ProtocolError::invalid(format!("{path} is incomplete")));
    }
    Ok((media_type.to_string(), data.to_string()))
}

fn parse_openai_tools(value: Option<&Value>) -> Result<Vec<CanonicalTool>, ProtocolError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let array = value
        .as_array()
        .ok_or_else(|| ProtocolError::invalid("tools must be an array"))?;
    let mut tools = Vec::new();
    for (index, item) in array.iter().enumerate() {
        let path = format!("tools[{index}]");
        let object = require_object(item, &path)?;
        let kind = require_non_empty_string(object, "type", &format!("{path}.type"))?;
        if kind != "function" {
            return Err(ProtocolError::unsupported(format!(
                "{path}.type is not supported"
            )));
        }
        let function = object
            .get("function")
            .ok_or_else(|| ProtocolError::invalid(format!("{path}.function is required")))?;
        let function = require_object(function, &format!("{path}.function"))?;
        let name = require_non_empty_string(function, "name", &format!("{path}.function.name"))?;
        let description = function
            .get("description")
            .and_then(|entry| entry.as_str())
            .map(ToString::to_string);
        let input_schema = function
            .get("parameters")
            .cloned()
            .unwrap_or_else(|| json!({"type":"object","properties":{}}));
        if !input_schema.is_object() {
            return Err(ProtocolError::invalid(format!(
                "{path}.function.parameters must be an object"
            )));
        }
        tools.push(CanonicalTool {
            name,
            description,
            input_schema,
        });
    }
    Ok(tools)
}

fn parse_openai_tool_choice(
    value: Option<&Value>,
) -> Result<Option<CanonicalToolChoice>, ProtocolError> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    if let Some(text) = value.as_str() {
        return match text {
            "auto" => Ok(Some(CanonicalToolChoice::Auto)),
            "required" => Ok(Some(CanonicalToolChoice::Required)),
            "none" => Ok(Some(CanonicalToolChoice::None)),
            _ => Err(ProtocolError::invalid("tool_choice is invalid")),
        };
    }
    let object = require_object(value, "tool_choice")?;
    let kind = require_non_empty_string(object, "type", "tool_choice.type")?;
    if kind != "function" {
        return Err(ProtocolError::unsupported(
            "tool_choice.type is not supported",
        ));
    }
    let function = object
        .get("function")
        .ok_or_else(|| ProtocolError::invalid("tool_choice.function is required"))?;
    let function = require_object(function, "tool_choice.function")?;
    let name = require_non_empty_string(function, "name", "tool_choice.function.name")?;
    Ok(Some(CanonicalToolChoice::Tool { name }))
}

fn parse_anthropic_request(
    object: &Map<String, Value>,
    options: ParseOptions<'_>,
) -> Result<CanonicalRequest, ProtocolError> {
    reject_unknown(
        object,
        &[
            "model",
            "max_tokens",
            "system",
            "messages",
            "temperature",
            "top_p",
            "stop_sequences",
            "tools",
            "tool_choice",
            "stream",
        ],
        "body",
    )?;
    let model = require_non_empty_string(object, "model", "body.model")?;
    let max_tokens = optional_u32(object, "max_tokens", "body.max_tokens")?
        .ok_or_else(|| ProtocolError::invalid("max_tokens is required"))?;
    let temperature = optional_f64(object, "temperature", "body.temperature")?;
    let top_p = optional_f64(object, "top_p", "body.top_p")?;
    let stream = options
        .stream_hint
        .or_else(|| object.get("stream").and_then(|entry| entry.as_bool()))
        .unwrap_or(false);
    let mut system = Vec::new();
    if let Some(value) = object.get("system") {
        match value {
            Value::String(text) => system.push(text.clone()),
            Value::Array(blocks) => {
                for (index, block) in blocks.iter().enumerate() {
                    let path = format!("system[{index}]");
                    let block = require_object(block, &path)?;
                    let kind = require_non_empty_string(block, "type", &format!("{path}.type"))?;
                    if kind != "text" {
                        return Err(ProtocolError::unsupported(format!(
                            "{path}.type is not supported"
                        )));
                    }
                    system.push(require_non_empty_string(
                        block,
                        "text",
                        &format!("{path}.text"),
                    )?);
                }
            }
            _ => return Err(ProtocolError::invalid("system must be a string or array")),
        }
    }
    let mut stop = Vec::new();
    if let Some(value) = object.get("stop_sequences") {
        let items = value
            .as_array()
            .ok_or_else(|| ProtocolError::invalid("stop_sequences must be an array"))?;
        for item in items {
            let text = item
                .as_str()
                .ok_or_else(|| ProtocolError::invalid("stop_sequences entries must be strings"))?;
            stop.push(text.to_string());
        }
    }
    let mut tool_use_names: HashMap<String, String> = HashMap::new();
    let raw_messages = object
        .get("messages")
        .and_then(|entry| entry.as_array())
        .ok_or_else(|| ProtocolError::invalid("messages must be an array"))?;
    if raw_messages.is_empty() {
        return Err(ProtocolError::invalid("messages must not be empty"));
    }
    let mut messages = Vec::new();
    for (index, item) in raw_messages.iter().enumerate() {
        let path = format!("messages[{index}]");
        let message = require_object(item, &path)?;
        let role = require_non_empty_string(message, "role", &format!("{path}.role"))?;
        let role = match role.as_str() {
            "user" => MessageRole::User,
            "assistant" => MessageRole::Assistant,
            _ => return Err(ProtocolError::invalid(format!("{path}.role is invalid"))),
        };
        let mut parts = Vec::new();
        let content = message
            .get("content")
            .ok_or_else(|| ProtocolError::invalid(format!("{path}.content is required")))?;
        match content {
            Value::String(text) => parts.push(Part::Text { text: text.clone() }),
            Value::Array(blocks) => {
                for (block_index, block) in blocks.iter().enumerate() {
                    let block_path = format!("{path}.content[{block_index}]");
                    let block = require_object(block, &block_path)?;
                    let kind =
                        require_non_empty_string(block, "type", &format!("{block_path}.type"))?;
                    match kind.as_str() {
                        "text" => parts.push(Part::Text {
                            text: require_non_empty_string(
                                block,
                                "text",
                                &format!("{block_path}.text"),
                            )?,
                        }),
                        "image" => {
                            let source = block.get("source").ok_or_else(|| {
                                ProtocolError::invalid(format!("{block_path}.source is required"))
                            })?;
                            let source = require_object(source, &format!("{block_path}.source"))?;
                            let source_type = require_non_empty_string(
                                source,
                                "type",
                                &format!("{block_path}.source.type"),
                            )?;
                            if source_type != "base64" {
                                return Err(ProtocolError::unsupported(format!(
                                    "{block_path}.source.type is not supported"
                                )));
                            }
                            let media_type = require_non_empty_string(
                                source,
                                "media_type",
                                &format!("{block_path}.source.media_type"),
                            )?;
                            let data = require_non_empty_string(
                                source,
                                "data",
                                &format!("{block_path}.source.data"),
                            )?;
                            parts.push(Part::Image { media_type, data });
                        }
                        "tool_use" => {
                            let id =
                                require_non_empty_string(block, "id", &format!("{block_path}.id"))?;
                            let name = require_non_empty_string(
                                block,
                                "name",
                                &format!("{block_path}.name"),
                            )?;
                            let input = block.get("input").cloned().ok_or_else(|| {
                                ProtocolError::invalid(format!("{block_path}.input is required"))
                            })?;
                            if !input.is_object() {
                                return Err(ProtocolError::invalid(format!(
                                    "{block_path}.input must be an object"
                                )));
                            }
                            tool_use_names.insert(id.clone(), name.clone());
                            parts.push(Part::ToolUse { id, name, input });
                        }
                        "tool_result" => {
                            let tool_use_id = require_non_empty_string(
                                block,
                                "tool_use_id",
                                &format!("{block_path}.tool_use_id"),
                            )?;
                            let result_content = match block.get("content") {
                                Some(Value::String(text)) => text.clone(),
                                Some(Value::Array(blocks)) => {
                                    let mut combined = String::new();
                                    for (inner_index, inner) in blocks.iter().enumerate() {
                                        let inner_path =
                                            format!("{block_path}.content[{inner_index}]");
                                        let inner = require_object(inner, &inner_path)?;
                                        let inner_type = require_non_empty_string(
                                            inner,
                                            "type",
                                            &format!("{inner_path}.type"),
                                        )?;
                                        if inner_type != "text" {
                                            return Err(ProtocolError::unsupported(format!(
                                                "{inner_path}.type is not supported"
                                            )));
                                        }
                                        combined.push_str(&require_non_empty_string(
                                            inner,
                                            "text",
                                            &format!("{inner_path}.text"),
                                        )?);
                                    }
                                    combined
                                }
                                _ => {
                                    return Err(ProtocolError::invalid(format!(
                                        "{block_path}.content is required"
                                    )));
                                }
                            };
                            let is_error = block
                                .get("is_error")
                                .and_then(|entry| entry.as_bool())
                                .unwrap_or(false);
                            parts.push(Part::ToolResult {
                                name: tool_use_names.get(&tool_use_id).cloned(),
                                tool_use_id,
                                content: result_content,
                                is_error,
                            });
                        }
                        _ => {
                            return Err(ProtocolError::unsupported(format!(
                                "{block_path}.type is not supported"
                            )));
                        }
                    }
                }
            }
            _ => return Err(ProtocolError::invalid(format!("{path}.content is invalid"))),
        }
        messages.push(CanonicalMessage { role, parts });
    }
    let mut tools = Vec::new();
    if let Some(value) = object.get("tools") {
        let items = value
            .as_array()
            .ok_or_else(|| ProtocolError::invalid("tools must be an array"))?;
        for (index, item) in items.iter().enumerate() {
            let path = format!("tools[{index}]");
            let tool = require_object(item, &path)?;
            let name = require_non_empty_string(tool, "name", &format!("{path}.name"))?;
            let description = tool
                .get("description")
                .and_then(|entry| entry.as_str())
                .map(ToString::to_string);
            let input_schema = tool.get("input_schema").cloned().ok_or_else(|| {
                ProtocolError::invalid(format!("{path}.input_schema is required"))
            })?;
            if !input_schema.is_object() {
                return Err(ProtocolError::invalid(format!(
                    "{path}.input_schema must be an object"
                )));
            }
            tools.push(CanonicalTool {
                name,
                description,
                input_schema,
            });
        }
    }
    let tool_choice = match object.get("tool_choice") {
        None | Some(Value::Null) => None,
        Some(Value::Object(choice)) => {
            let kind = require_non_empty_string(choice, "type", "tool_choice.type")?;
            match kind.as_str() {
                "auto" => Some(CanonicalToolChoice::Auto),
                "any" => Some(CanonicalToolChoice::Required),
                "none" => Some(CanonicalToolChoice::None),
                "tool" => {
                    let name = require_non_empty_string(choice, "name", "tool_choice.name")?;
                    Some(CanonicalToolChoice::Tool { name })
                }
                _ => {
                    return Err(ProtocolError::unsupported(
                        "tool_choice.type is not supported",
                    ));
                }
            }
        }
        _ => return Err(ProtocolError::invalid("tool_choice must be an object")),
    };
    Ok(CanonicalRequest {
        model,
        system,
        messages,
        tools,
        tool_choice,
        max_tokens: Some(max_tokens),
        temperature,
        top_p,
        stop,
        stream,
        response_format: None,
    })
}

fn parse_gemini_request(
    object: &Map<String, Value>,
    options: ParseOptions<'_>,
) -> Result<CanonicalRequest, ProtocolError> {
    reject_unknown(
        object,
        &[
            "contents",
            "systemInstruction",
            "tools",
            "toolConfig",
            "generationConfig",
        ],
        "body",
    )?;
    let model = options
        .model_hint
        .filter(|entry| !entry.trim().is_empty())
        .ok_or_else(|| ProtocolError::invalid("model is missing from request path"))?
        .to_string();
    let stream = options.stream_hint.unwrap_or(false);
    let mut system = Vec::new();
    if let Some(value) = object.get("systemInstruction") {
        let instruction = require_object(value, "systemInstruction")?;
        let parts = instruction
            .get("parts")
            .and_then(|entry| entry.as_array())
            .ok_or_else(|| ProtocolError::invalid("systemInstruction.parts must be an array"))?;
        for (index, part) in parts.iter().enumerate() {
            let path = format!("systemInstruction.parts[{index}]");
            let part = require_object(part, &path)?;
            system.push(require_non_empty_string(
                part,
                "text",
                &format!("{path}.text"),
            )?);
        }
    }
    let raw_contents = object
        .get("contents")
        .and_then(|entry| entry.as_array())
        .ok_or_else(|| ProtocolError::invalid("contents must be an array"))?;
    if raw_contents.is_empty() {
        return Err(ProtocolError::invalid("contents must not be empty"));
    }
    let mut tool_names: HashMap<String, VecDeque<String>> = HashMap::new();
    let mut messages = Vec::new();
    for (index, item) in raw_contents.iter().enumerate() {
        let path = format!("contents[{index}]");
        let content = require_object(item, &path)?;
        let role_text = content
            .get("role")
            .and_then(|entry| entry.as_str())
            .unwrap_or("user");
        let role = match role_text {
            "user" => MessageRole::User,
            "model" => MessageRole::Assistant,
            _ => return Err(ProtocolError::invalid(format!("{path}.role is invalid"))),
        };
        let parts = content
            .get("parts")
            .and_then(|entry| entry.as_array())
            .ok_or_else(|| ProtocolError::invalid(format!("{path}.parts must be an array")))?;
        let mut canonical_parts = Vec::new();
        for (part_index, part) in parts.iter().enumerate() {
            let part_path = format!("{path}.parts[{part_index}]");
            let part = require_object(part, &part_path)?;
            if let Some(text) = part.get("text") {
                let text = text.as_str().ok_or_else(|| {
                    ProtocolError::invalid(format!("{part_path}.text must be a string"))
                })?;
                canonical_parts.push(Part::Text {
                    text: text.to_string(),
                });
            } else if let Some(inline) = part.get("inlineData") {
                let inline = require_object(inline, &format!("{part_path}.inlineData"))?;
                let media_type = require_non_empty_string(
                    inline,
                    "mimeType",
                    &format!("{part_path}.inlineData.mimeType"),
                )?;
                let data = require_non_empty_string(
                    inline,
                    "data",
                    &format!("{part_path}.inlineData.data"),
                )?;
                canonical_parts.push(Part::Image { media_type, data });
            } else if let Some(call) = part.get("functionCall") {
                let call = require_object(call, &format!("{part_path}.functionCall"))?;
                let name = require_non_empty_string(
                    call,
                    "name",
                    &format!("{part_path}.functionCall.name"),
                )?;
                let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                if !args.is_object() {
                    return Err(ProtocolError::invalid(format!(
                        "{part_path}.functionCall.args must be an object"
                    )));
                }
                let id = call
                    .get("id")
                    .and_then(|entry| entry.as_str())
                    .filter(|entry| !entry.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("call_{}_{}", name, index));
                tool_names
                    .entry(name.clone())
                    .or_default()
                    .push_back(id.clone());
                canonical_parts.push(Part::ToolUse {
                    id,
                    name,
                    input: args,
                });
            } else if let Some(response) = part.get("functionResponse") {
                let response = require_object(response, &format!("{part_path}.functionResponse"))?;
                let name = require_non_empty_string(
                    response,
                    "name",
                    &format!("{part_path}.functionResponse.name"),
                )?;
                let result = response
                    .get("response")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let (content, is_error) = extract_gemini_function_response(&result);
                let tool_use_id = tool_names
                    .get_mut(&name)
                    .and_then(|entries| entries.pop_front())
                    .unwrap_or_else(|| format!("call_{name}_0"));
                canonical_parts.push(Part::ToolResult {
                    tool_use_id,
                    name: Some(name),
                    content,
                    is_error,
                });
            } else {
                return Err(ProtocolError::unsupported(format!(
                    "{part_path} is not supported"
                )));
            }
        }
        messages.push(CanonicalMessage {
            role,
            parts: canonical_parts,
        });
    }
    let mut tools = Vec::new();
    if let Some(value) = object.get("tools") {
        let items = value
            .as_array()
            .ok_or_else(|| ProtocolError::invalid("tools must be an array"))?;
        for (index, item) in items.iter().enumerate() {
            let path = format!("tools[{index}]");
            let tool = require_object(item, &path)?;
            let declarations = tool
                .get("functionDeclarations")
                .and_then(|entry| entry.as_array())
                .ok_or_else(|| ProtocolError::unsupported(format!("{path} is not supported")))?;
            for (decl_index, declaration) in declarations.iter().enumerate() {
                let decl_path = format!("{path}.functionDeclarations[{decl_index}]");
                let declaration = require_object(declaration, &decl_path)?;
                let name =
                    require_non_empty_string(declaration, "name", &format!("{decl_path}.name"))?;
                let description = declaration
                    .get("description")
                    .and_then(|entry| entry.as_str())
                    .map(ToString::to_string);
                let input_schema = declaration
                    .get("parameters")
                    .cloned()
                    .unwrap_or_else(|| json!({"type":"object","properties":{}}));
                if !input_schema.is_object() {
                    return Err(ProtocolError::invalid(format!(
                        "{decl_path}.parameters must be an object"
                    )));
                }
                tools.push(CanonicalTool {
                    name,
                    description,
                    input_schema,
                });
            }
        }
    }
    let tool_choice = if let Some(value) = object.get("toolConfig") {
        let config = require_object(value, "toolConfig")?;
        let calling = config.get("functionCallingConfig").ok_or_else(|| {
            ProtocolError::invalid("toolConfig.functionCallingConfig is required")
        })?;
        let calling = require_object(calling, "toolConfig.functionCallingConfig")?;
        let mode = calling
            .get("mode")
            .and_then(|entry| entry.as_str())
            .unwrap_or("AUTO");
        let allowed = calling
            .get("allowedFunctionNames")
            .and_then(|entry| entry.as_array())
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| entry.as_str().map(ToString::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        match mode {
            "AUTO" => Some(CanonicalToolChoice::Auto),
            "ANY" => {
                if allowed.len() == 1 {
                    Some(CanonicalToolChoice::Tool {
                        name: allowed[0].clone(),
                    })
                } else {
                    Some(CanonicalToolChoice::Required)
                }
            }
            "NONE" => Some(CanonicalToolChoice::None),
            _ => {
                return Err(ProtocolError::invalid(
                    "toolConfig.functionCallingConfig.mode is invalid",
                ));
            }
        }
    } else {
        None
    };
    let mut temperature = None;
    let mut top_p = None;
    let mut max_tokens = None;
    let mut stop = Vec::new();
    let mut response_format = None;
    if let Some(value) = object.get("generationConfig") {
        let config = require_object(value, "generationConfig")?;
        reject_unknown(
            config,
            &[
                "temperature",
                "topP",
                "maxOutputTokens",
                "stopSequences",
                "responseMimeType",
                "responseSchema",
            ],
            "generationConfig",
        )?;
        temperature = optional_f64(config, "temperature", "generationConfig.temperature")?;
        top_p = optional_f64(config, "topP", "generationConfig.topP")?;
        max_tokens = optional_u32(
            config,
            "maxOutputTokens",
            "generationConfig.maxOutputTokens",
        )?;
        if let Some(value) = config.get("stopSequences") {
            let items = value.as_array().ok_or_else(|| {
                ProtocolError::invalid("generationConfig.stopSequences must be an array")
            })?;
            for item in items {
                stop.push(
                    item.as_str()
                        .ok_or_else(|| {
                            ProtocolError::invalid("stopSequences entries must be strings")
                        })?
                        .to_string(),
                );
            }
        }
        if let Some(mime) = config
            .get("responseMimeType")
            .and_then(|entry| entry.as_str())
        {
            if mime == "application/json" {
                if let Some(schema) = config.get("responseSchema") {
                    if !schema.is_object() {
                        return Err(ProtocolError::invalid(
                            "generationConfig.responseSchema must be an object",
                        ));
                    }
                    response_format = Some(json!({
                        "type": "json_schema",
                        "json_schema": {"schema": schema},
                    }));
                } else {
                    response_format = Some(json!({"type": "json_object"}));
                }
            } else {
                return Err(ProtocolError::unsupported(
                    "generationConfig.responseMimeType is not supported",
                ));
            }
        }
    }
    Ok(CanonicalRequest {
        model,
        system,
        messages,
        tools,
        tool_choice,
        max_tokens,
        temperature,
        top_p,
        stop,
        stream,
        response_format,
    })
}

fn extract_gemini_function_response(value: &Value) -> (String, bool) {
    let object = value.as_object();
    let is_error = object
        .and_then(|entries| entries.get("error"))
        .is_some_and(|entry| !entry.is_null());
    if let Some(entries) = object {
        if let Some(result) = entries.get("result") {
            return (
                match result {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                },
                is_error,
            );
        }
        if let Some(error) = entries.get("error") {
            return (
                match error {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                },
                true,
            );
        }
    }
    (
        match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        },
        is_error,
    )
}

pub fn encode_request(
    protocol: Protocol,
    request: &CanonicalRequest,
    model: &str,
) -> Result<Value, ProtocolError> {
    match protocol {
        Protocol::Openai => encode_openai_request(request, model),
        Protocol::Anthropic => encode_anthropic_request(request, model),
        Protocol::Gemini => encode_gemini_request(request, model),
    }
}

fn encode_openai_request(request: &CanonicalRequest, model: &str) -> Result<Value, ProtocolError> {
    let mut messages = Vec::new();
    if !request.system.is_empty() {
        messages.push(json!({
            "role": "system",
            "content": request.system.join("\n\n"),
        }));
    }
    for message in &request.messages {
        match message.role {
            MessageRole::User => {
                let mut content_parts: Vec<Value> = Vec::new();
                let mut has_image = false;
                let flush = |content_parts: &mut Vec<Value>,
                             has_image: &mut bool,
                             messages: &mut Vec<Value>| {
                    if content_parts.is_empty() {
                        return;
                    }
                    let content = if *has_image {
                        Value::Array(std::mem::take(content_parts))
                    } else {
                        let mut text = String::new();
                        for part in content_parts.drain(..) {
                            if let Some(value) = part.get("text").and_then(|entry| entry.as_str()) {
                                text.push_str(value);
                            }
                        }
                        Value::String(text)
                    };
                    messages.push(json!({"role": "user", "content": content}));
                    *has_image = false;
                };
                for part in &message.parts {
                    match part {
                        Part::Text { text } => {
                            content_parts.push(json!({"type": "text", "text": text}));
                        }
                        Part::Image { media_type, data } => {
                            has_image = true;
                            content_parts.push(json!({
                                "type": "image_url",
                                "image_url": {"url": format!("data:{media_type};base64,{data}")},
                            }));
                        }
                        Part::ToolUse { .. } => {
                            return Err(ProtocolError::invalid(
                                "tool_use part must be in an assistant message",
                            ));
                        }
                        Part::ToolResult {
                            tool_use_id,
                            content,
                            ..
                        } => {
                            flush(&mut content_parts, &mut has_image, &mut messages);
                            messages.push(json!({
                                "role": "tool",
                                "tool_call_id": tool_use_id,
                                "content": content,
                            }));
                        }
                    }
                }
                flush(&mut content_parts, &mut has_image, &mut messages);
            }
            MessageRole::Assistant => {
                let mut text = String::new();
                let mut tool_calls = Vec::new();
                for part in &message.parts {
                    match part {
                        Part::Text { text: value } => text.push_str(value),
                        Part::ToolUse { id, name, input } => {
                            tool_calls.push(json!({
                                "id": id,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": serde_json::to_string(input).map_err(|_| ProtocolError::invalid("tool input cannot be serialized"))?,
                                },
                            }));
                        }
                        Part::Image { .. } => {
                            return Err(ProtocolError::unsupported(
                                "assistant image parts are not supported",
                            ));
                        }
                        Part::ToolResult { .. } => {
                            return Err(ProtocolError::invalid(
                                "tool_result part must be in a user message",
                            ));
                        }
                    }
                }
                let content = if text.is_empty() && !tool_calls.is_empty() {
                    Value::Null
                } else {
                    Value::String(text)
                };
                let mut message = json!({"role": "assistant", "content": content});
                if !tool_calls.is_empty() {
                    message["tool_calls"] = Value::Array(tool_calls);
                }
                messages.push(message);
            }
        }
    }
    let mut body = json!({
        "model": model,
        "messages": messages,
        "stream": request.stream,
    });
    if let Some(value) = request.max_tokens {
        body["max_tokens"] = json!(value);
    }
    if let Some(value) = request.temperature {
        body["temperature"] = json!(value);
    }
    if let Some(value) = request.top_p {
        body["top_p"] = json!(value);
    }
    if !request.stop.is_empty() {
        body["stop"] = json!(request.stop);
    }
    if !request.tools.is_empty() {
        let tools = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.input_schema,
                    },
                })
            })
            .collect::<Vec<_>>();
        body["tools"] = Value::Array(tools);
    }
    if let Some(choice) = &request.tool_choice {
        body["tool_choice"] = match choice {
            CanonicalToolChoice::Auto => json!("auto"),
            CanonicalToolChoice::Required => json!("required"),
            CanonicalToolChoice::None => json!("none"),
            CanonicalToolChoice::Tool { name } => json!({
                "type": "function",
                "function": {"name": name},
            }),
        };
    }
    if let Some(response_format) = &request.response_format {
        body["response_format"] = response_format.clone();
    }
    Ok(body)
}

fn encode_anthropic_request(
    request: &CanonicalRequest,
    model: &str,
) -> Result<Value, ProtocolError> {
    if request.response_format.is_some() {
        return Err(ProtocolError::unsupported(
            "structured output is not supported by anthropic",
        ));
    }
    let mut messages: Vec<Value> = Vec::new();
    for message in &request.messages {
        let role = match message.role {
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
        };
        let mut blocks = Vec::new();
        for part in &message.parts {
            match part {
                Part::Text { text } => blocks.push(json!({"type":"text","text":text})),
                Part::Image { media_type, data } => blocks.push(json!({
                    "type": "image",
                    "source": {"type": "base64", "media_type": media_type, "data": data},
                })),
                Part::ToolUse { id, name, input } => blocks.push(json!({
                    "type": "tool_use",
                    "id": id,
                    "name": name,
                    "input": input,
                })),
                Part::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                    ..
                } => {
                    let mut block = json!({
                        "type": "tool_result",
                        "tool_use_id": tool_use_id,
                        "content": content,
                    });
                    if *is_error {
                        block["is_error"] = json!(true);
                    }
                    blocks.push(block);
                }
            }
        }
        if let Some(last) = messages.last_mut() {
            if last.get("role").and_then(|entry| entry.as_str()) == Some(role) {
                if let Some(content) = last
                    .get_mut("content")
                    .and_then(|entry| entry.as_array_mut())
                {
                    content.extend(blocks);
                    continue;
                }
            }
        }
        messages.push(json!({"role": role, "content": blocks}));
    }
    let mut body = json!({
        "model": model,
        "max_tokens": request.max_tokens.unwrap_or(DEFAULT_ANTHROPIC_MAX_TOKENS),
        "messages": messages,
        "stream": request.stream,
    });
    if !request.system.is_empty() {
        body["system"] = json!(request.system.join("\n\n"));
    }
    if let Some(value) = request.temperature {
        body["temperature"] = json!(value);
    }
    if let Some(value) = request.top_p {
        body["top_p"] = json!(value);
    }
    if !request.stop.is_empty() {
        body["stop_sequences"] = json!(request.stop);
    }
    if !request.tools.is_empty() {
        let tools = request
            .tools
            .iter()
            .map(|tool| {
                let mut value = json!({
                    "name": tool.name,
                    "input_schema": tool.input_schema,
                });
                if let Some(description) = &tool.description {
                    value["description"] = json!(description);
                }
                value
            })
            .collect::<Vec<_>>();
        body["tools"] = Value::Array(tools);
    }
    if let Some(choice) = &request.tool_choice {
        match choice {
            CanonicalToolChoice::Auto => body["tool_choice"] = json!({"type":"auto"}),
            CanonicalToolChoice::Required => body["tool_choice"] = json!({"type":"any"}),
            CanonicalToolChoice::None => {
                body.as_object_mut().map(|entries| entries.remove("tools"));
                body.as_object_mut()
                    .map(|entries| entries.remove("tool_choice"));
            }
            CanonicalToolChoice::Tool { name } => {
                body["tool_choice"] = json!({"type":"tool","name":name});
            }
        }
    }
    Ok(body)
}

fn encode_gemini_request(request: &CanonicalRequest, model: &str) -> Result<Value, ProtocolError> {
    let _ = model;
    let mut contents = Vec::new();
    let mut pending_tool_names: HashMap<String, String> = HashMap::new();
    for message in &request.messages {
        let role = match message.role {
            MessageRole::User => "user",
            MessageRole::Assistant => "model",
        };
        let mut parts = Vec::new();
        for part in &message.parts {
            match part {
                Part::Text { text } => parts.push(json!({"text": text})),
                Part::Image { media_type, data } => parts.push(json!({
                    "inlineData": {"mimeType": media_type, "data": data},
                })),
                Part::ToolUse { id, name, input } => {
                    pending_tool_names.insert(id.clone(), name.clone());
                    parts.push(json!({
                        "functionCall": {"name": name, "args": input},
                    }));
                }
                Part::ToolResult {
                    tool_use_id,
                    name,
                    content,
                    is_error,
                } => {
                    let resolved_name = name
                        .clone()
                        .or_else(|| pending_tool_names.get(tool_use_id).cloned())
                        .ok_or_else(|| {
                            ProtocolError::invalid("tool result is missing its function name")
                        })?;
                    let response = if *is_error {
                        json!({"error": content})
                    } else {
                        json!({"result": content})
                    };
                    parts.push(json!({
                        "functionResponse": {"name": resolved_name, "response": response},
                    }));
                }
            }
        }
        contents.push(json!({"role": role, "parts": parts}));
    }
    let mut body = json!({"contents": contents});
    if !request.system.is_empty() {
        body["systemInstruction"] = json!({
            "parts": request.system.iter().map(|text| json!({"text": text})).collect::<Vec<_>>()
        });
    }
    if !request.tools.is_empty() {
        let declarations = request
            .tools
            .iter()
            .map(|tool| {
                let mut value = json!({
                    "name": tool.name,
                    "parameters": tool.input_schema,
                });
                if let Some(description) = &tool.description {
                    value["description"] = json!(description);
                }
                value
            })
            .collect::<Vec<_>>();
        body["tools"] = json!([{"functionDeclarations": declarations}]);
    }
    if let Some(choice) = &request.tool_choice {
        let calling = match choice {
            CanonicalToolChoice::Auto => json!({"mode":"AUTO"}),
            CanonicalToolChoice::Required => json!({"mode":"ANY"}),
            CanonicalToolChoice::None => json!({"mode":"NONE"}),
            CanonicalToolChoice::Tool { name } => {
                json!({"mode":"ANY","allowedFunctionNames":[name]})
            }
        };
        body["toolConfig"] = json!({"functionCallingConfig": calling});
    }
    let mut generation = Map::new();
    if let Some(value) = request.temperature {
        generation.insert("temperature".to_string(), json!(value));
    }
    if let Some(value) = request.top_p {
        generation.insert("topP".to_string(), json!(value));
    }
    if let Some(value) = request.max_tokens {
        generation.insert("maxOutputTokens".to_string(), json!(value));
    }
    if !request.stop.is_empty() {
        generation.insert("stopSequences".to_string(), json!(request.stop));
    }
    if let Some(response_format) = &request.response_format {
        match response_format.get("type").and_then(|entry| entry.as_str()) {
            Some("json_object") => {
                generation.insert("responseMimeType".to_string(), json!("application/json"));
            }
            Some("json_schema") => {
                generation.insert("responseMimeType".to_string(), json!("application/json"));
                if let Some(schema) = response_format
                    .get("json_schema")
                    .and_then(|entry| entry.get("schema"))
                {
                    generation.insert("responseSchema".to_string(), schema.clone());
                }
            }
            _ => {
                return Err(ProtocolError::unsupported(
                    "response_format is not supported by gemini",
                ));
            }
        }
    }
    if !generation.is_empty() {
        body["generationConfig"] = Value::Object(generation);
    }
    Ok(body)
}

pub fn parse_response(
    protocol: Protocol,
    body: &Value,
) -> Result<CanonicalResponse, ProtocolError> {
    match protocol {
        Protocol::Openai => parse_openai_response(body),
        Protocol::Anthropic => parse_anthropic_response(body),
        Protocol::Gemini => parse_gemini_response(body),
    }
}

fn parse_openai_response(body: &Value) -> Result<CanonicalResponse, ProtocolError> {
    let object = require_object(body, "upstream body")?;
    let choices = object
        .get("choices")
        .and_then(|entry| entry.as_array())
        .ok_or_else(|| ProtocolError::upstream("choices must be an array"))?;
    let choice = choices
        .first()
        .ok_or_else(|| ProtocolError::upstream("choices must not be empty"))?;
    let choice = require_object(choice, "choices[0]")?;
    let message = choice
        .get("message")
        .ok_or_else(|| ProtocolError::upstream("choices[0].message is missing"))?;
    let message = require_object(message, "choices[0].message")?;
    let mut content = Vec::new();
    if let Some(value) = message.get("content") {
        if let Some(text) = value.as_str() {
            if !text.is_empty() {
                content.push(ResponsePart::Text {
                    text: text.to_string(),
                });
            }
        } else if let Some(parts) = value.as_array() {
            for part in parts {
                let part = require_object(part, "choices[0].message.content")?;
                if let Some(text) = part.get("text").and_then(|entry| entry.as_str()) {
                    content.push(ResponsePart::Text {
                        text: text.to_string(),
                    });
                } else {
                    return Err(ProtocolError::unsupported(
                        "message content part is not supported",
                    ));
                }
            }
        }
    }
    if let Some(reasoning) = message
        .get("reasoning_content")
        .and_then(|entry| entry.as_str())
    {
        content.insert(
            0,
            ResponsePart::Reasoning {
                text: reasoning.to_string(),
            },
        );
    }
    if let Some(tool_calls) = message.get("tool_calls") {
        let calls = tool_calls
            .as_array()
            .ok_or_else(|| ProtocolError::upstream("tool_calls must be an array"))?;
        for (index, call) in calls.iter().enumerate() {
            let call = require_object(call, "tool_calls")?;
            let id = call
                .get("id")
                .and_then(|entry| entry.as_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("call_{}", index));
            let function = call
                .get("function")
                .ok_or_else(|| ProtocolError::upstream("tool_calls.function is missing"))?;
            let function = require_object(function, "tool_calls.function")?;
            let name = require_non_empty_string(function, "name", "tool_calls.function.name")
                .map_err(|_| ProtocolError::upstream("tool_calls.function.name is missing"))?;
            let arguments_raw = function
                .get("arguments")
                .and_then(|entry| entry.as_str())
                .unwrap_or("{}");
            let arguments: Value = serde_json::from_str(arguments_raw)
                .unwrap_or_else(|_| Value::String(arguments_raw.to_string()));
            content.push(ResponsePart::ToolCall {
                id,
                name,
                arguments,
            });
        }
    }
    let finish_reason = choice
        .get("finish_reason")
        .and_then(|entry| entry.as_str())
        .unwrap_or("stop");
    let stop_reason = match finish_reason {
        "stop" => StopReason::EndTurn,
        "length" => StopReason::MaxTokens,
        "tool_calls" | "function_call" => StopReason::ToolUse,
        "content_filter" => StopReason::ContentFilter,
        other => StopReason::Other(other.to_string()),
    };
    let usage = extract_usage_from_openai(object).unwrap_or_default();
    Ok(CanonicalResponse {
        id: object
            .get("id")
            .and_then(|entry| entry.as_str())
            .map(ToString::to_string),
        model: object
            .get("model")
            .and_then(|entry| entry.as_str())
            .map(ToString::to_string),
        content,
        stop_reason,
        usage,
    })
}

fn parse_anthropic_response(body: &Value) -> Result<CanonicalResponse, ProtocolError> {
    let object = require_object(body, "upstream body")?;
    let blocks = object
        .get("content")
        .and_then(|entry| entry.as_array())
        .ok_or_else(|| ProtocolError::upstream("content must be an array"))?;
    let mut content = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let block = require_object(block, "content")?;
        let kind = block
            .get("type")
            .and_then(|entry| entry.as_str())
            .ok_or_else(|| ProtocolError::upstream(format!("content[{index}].type is missing")))?;
        match kind {
            "text" => {
                let text = block
                    .get("text")
                    .and_then(|entry| entry.as_str())
                    .unwrap_or("");
                content.push(ResponsePart::Text {
                    text: text.to_string(),
                });
            }
            "thinking" => {
                let text = block
                    .get("thinking")
                    .and_then(|entry| entry.as_str())
                    .unwrap_or("");
                content.push(ResponsePart::Reasoning {
                    text: text.to_string(),
                });
            }
            "tool_use" => {
                let id = block
                    .get("id")
                    .and_then(|entry| entry.as_str())
                    .ok_or_else(|| ProtocolError::upstream("tool_use.id is missing"))?
                    .to_string();
                let name = block
                    .get("name")
                    .and_then(|entry| entry.as_str())
                    .ok_or_else(|| ProtocolError::upstream("tool_use.name is missing"))?
                    .to_string();
                let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                content.push(ResponsePart::ToolCall {
                    id,
                    name,
                    arguments: input,
                });
            }
            _ => {
                return Err(ProtocolError::unsupported(
                    "upstream content block type is not supported",
                ));
            }
        }
    }
    let stop_reason = match object.get("stop_reason").and_then(|entry| entry.as_str()) {
        Some("end_turn") => StopReason::EndTurn,
        Some("max_tokens") => StopReason::MaxTokens,
        Some("tool_use") => StopReason::ToolUse,
        Some("stop_sequence") => StopReason::StopSequence,
        Some("refusal") => StopReason::Safety,
        Some(other) => StopReason::Other(other.to_string()),
        None => StopReason::EndTurn,
    };
    let usage = object
        .get("usage")
        .and_then(|entry| entry.as_object())
        .map(|entries| TokenUsage {
            input_tokens: entries
                .get("input_tokens")
                .and_then(|entry| entry.as_u64())
                .unwrap_or(0),
            output_tokens: entries
                .get("output_tokens")
                .and_then(|entry| entry.as_u64())
                .unwrap_or(0),
        })
        .unwrap_or_default();
    Ok(CanonicalResponse {
        id: object
            .get("id")
            .and_then(|entry| entry.as_str())
            .map(ToString::to_string),
        model: object
            .get("model")
            .and_then(|entry| entry.as_str())
            .map(ToString::to_string),
        content,
        stop_reason,
        usage,
    })
}

fn parse_gemini_response(body: &Value) -> Result<CanonicalResponse, ProtocolError> {
    let object = require_object(body, "upstream body")?;
    let candidates = object
        .get("candidates")
        .and_then(|entry| entry.as_array())
        .ok_or_else(|| ProtocolError::upstream("candidates must be an array"))?;
    let candidate = candidates
        .first()
        .ok_or_else(|| ProtocolError::upstream("candidates must not be empty"))?;
    let candidate = require_object(candidate, "candidates[0]")?;
    let content_object = candidate
        .get("content")
        .ok_or_else(|| ProtocolError::upstream("candidates[0].content is missing"))?;
    let content_object = require_object(content_object, "candidates[0].content")?;
    let parts = content_object
        .get("parts")
        .and_then(|entry| entry.as_array())
        .ok_or_else(|| ProtocolError::upstream("candidates[0].content.parts must be an array"))?;
    let mut content = Vec::new();
    let mut tool_index = 0usize;
    for part in parts {
        let part = require_object(part, "content.parts")?;
        if let Some(text) = part.get("text").and_then(|entry| entry.as_str()) {
            if part
                .get("thought")
                .and_then(|entry| entry.as_bool())
                .unwrap_or(false)
            {
                content.push(ResponsePart::Reasoning {
                    text: text.to_string(),
                });
            } else {
                content.push(ResponsePart::Text {
                    text: text.to_string(),
                });
            }
        } else if let Some(call) = part.get("functionCall") {
            let call = require_object(call, "functionCall")?;
            let name = call
                .get("name")
                .and_then(|entry| entry.as_str())
                .ok_or_else(|| ProtocolError::upstream("functionCall.name is missing"))?
                .to_string();
            let arguments = call.get("args").cloned().unwrap_or_else(|| json!({}));
            let id = call
                .get("id")
                .and_then(|entry| entry.as_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("call_{}_{}", name, tool_index));
            tool_index += 1;
            content.push(ResponsePart::ToolCall {
                id,
                name,
                arguments,
            });
        } else {
            return Err(ProtocolError::unsupported(
                "upstream Gemini part is not supported",
            ));
        }
    }
    let finish = candidate
        .get("finishReason")
        .and_then(|entry| entry.as_str())
        .unwrap_or("STOP");
    let stop_reason = match finish {
        "STOP" => StopReason::EndTurn,
        "MAX_TOKENS" => StopReason::MaxTokens,
        "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" => StopReason::Safety,
        "MALFORMED_FUNCTION_CALL" | "UNEXPECTED_TOOL_CALL" => StopReason::Other(finish.to_string()),
        other => StopReason::Other(other.to_string()),
    };
    let usage = object
        .get("usageMetadata")
        .and_then(|entry| entry.as_object())
        .map(|entries| TokenUsage {
            input_tokens: entries
                .get("promptTokenCount")
                .and_then(|entry| entry.as_u64())
                .unwrap_or(0),
            output_tokens: entries
                .get("candidatesTokenCount")
                .and_then(|entry| entry.as_u64())
                .unwrap_or(0),
        })
        .unwrap_or_default();
    Ok(CanonicalResponse {
        id: object
            .get("responseId")
            .and_then(|entry| entry.as_str())
            .map(ToString::to_string),
        model: object
            .get("modelVersion")
            .and_then(|entry| entry.as_str())
            .map(ToString::to_string),
        content,
        stop_reason,
        usage,
    })
}

pub fn encode_response(
    protocol: Protocol,
    response: &CanonicalResponse,
    model: &str,
) -> Result<Value, ProtocolError> {
    match protocol {
        Protocol::Openai => encode_openai_response(response, model),
        Protocol::Anthropic => encode_anthropic_response(response, model),
        Protocol::Gemini => encode_gemini_response(response, model),
    }
}

fn generated_id(prefix: &str) -> String {
    let mut bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut bytes);
    format!("{prefix}{}", hex::encode(bytes))
}

fn encode_openai_response(
    response: &CanonicalResponse,
    model: &str,
) -> Result<Value, ProtocolError> {
    let mut text = String::new();
    let mut reasoning: Option<String> = None;
    let mut tool_calls = Vec::new();
    for part in &response.content {
        match part {
            ResponsePart::Text { text: value } => text.push_str(value),
            ResponsePart::Reasoning { text: value } => {
                reasoning = Some(match reasoning.take() {
                    Some(mut existing) => {
                        existing.push_str(value);
                        existing
                    }
                    None => value.clone(),
                });
            }
            ResponsePart::ToolCall {
                id,
                name,
                arguments,
            } => {
                tool_calls.push(json!({
                    "id": id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": serde_json::to_string(arguments).map_err(|_| ProtocolError::invalid("tool arguments cannot be serialized"))?,
                    },
                }));
            }
        }
    }
    let content = if text.is_empty() && !tool_calls.is_empty() {
        Value::Null
    } else {
        Value::String(text)
    };
    let mut message = json!({"role": "assistant", "content": content});
    if !tool_calls.is_empty() {
        message["tool_calls"] = Value::Array(tool_calls);
    }
    if let Some(reasoning) = reasoning {
        message["reasoning_content"] = json!(reasoning);
    }
    let finish_reason = match &response.stop_reason {
        StopReason::EndTurn | StopReason::StopSequence => "stop",
        StopReason::MaxTokens => "length",
        StopReason::ToolUse => "tool_calls",
        StopReason::Safety | StopReason::ContentFilter => "content_filter",
        StopReason::Other(_) => "stop",
    };
    Ok(json!({
        "id": response.id.clone().unwrap_or_else(|| generated_id("chatcmpl-")),
        "object": "chat.completion",
        "created": now_millis() / 1000,
        "model": response.model.clone().unwrap_or_else(|| model.to_string()),
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": finish_reason,
        }],
        "usage": {
            "prompt_tokens": response.usage.input_tokens,
            "completion_tokens": response.usage.output_tokens,
            "total_tokens": response.usage.total(),
        },
    }))
}

fn encode_anthropic_response(
    response: &CanonicalResponse,
    model: &str,
) -> Result<Value, ProtocolError> {
    let mut content = Vec::new();
    for part in &response.content {
        match part {
            ResponsePart::Text { text } => content.push(json!({"type":"text","text":text})),
            ResponsePart::Reasoning { text } => {
                content.push(json!({"type":"thinking","thinking":text}))
            }
            ResponsePart::ToolCall {
                id,
                name,
                arguments,
            } => content.push(json!({
                "type": "tool_use",
                "id": id,
                "name": name,
                "input": arguments,
            })),
        }
    }
    let stop_reason = match &response.stop_reason {
        StopReason::EndTurn => "end_turn",
        StopReason::MaxTokens => "max_tokens",
        StopReason::ToolUse => "tool_use",
        StopReason::StopSequence => "stop_sequence",
        StopReason::Safety | StopReason::ContentFilter => "refusal",
        StopReason::Other(_) => "end_turn",
    };
    Ok(json!({
        "id": response.id.clone().unwrap_or_else(|| generated_id("msg_")),
        "type": "message",
        "role": "assistant",
        "model": response.model.clone().unwrap_or_else(|| model.to_string()),
        "content": content,
        "stop_reason": stop_reason,
        "stop_sequence": null,
        "usage": {
            "input_tokens": response.usage.input_tokens,
            "output_tokens": response.usage.output_tokens,
        },
    }))
}

fn encode_gemini_response(
    response: &CanonicalResponse,
    model: &str,
) -> Result<Value, ProtocolError> {
    let mut parts = Vec::new();
    for part in &response.content {
        match part {
            ResponsePart::Text { text } => parts.push(json!({"text": text})),
            ResponsePart::Reasoning { text } => parts.push(json!({"text": text, "thought": true})),
            ResponsePart::ToolCall {
                name, arguments, ..
            } => parts.push(json!({
                "functionCall": {"name": name, "args": arguments},
            })),
        }
    }
    let finish_reason = match &response.stop_reason {
        StopReason::EndTurn | StopReason::StopSequence => "STOP",
        StopReason::MaxTokens => "MAX_TOKENS",
        StopReason::ToolUse => "STOP",
        StopReason::Safety | StopReason::ContentFilter => "SAFETY",
        StopReason::Other(value) => value.as_str(),
    };
    Ok(json!({
        "candidates": [{
            "content": {"role": "model", "parts": parts},
            "finishReason": finish_reason,
            "index": 0,
        }],
        "usageMetadata": {
            "promptTokenCount": response.usage.input_tokens,
            "candidatesTokenCount": response.usage.output_tokens,
            "totalTokenCount": response.usage.total(),
        },
        "modelVersion": response.model.clone().unwrap_or_else(|| model.to_string()),
    }))
}

pub fn extract_usage(protocol: Protocol, value: &Value) -> Option<TokenUsage> {
    match protocol {
        Protocol::Openai => {
            let object = value.as_object()?;
            if let Some(usage) = object.get("usage") {
                return parse_openai_usage(usage);
            }
            if let Some(usage) = object
                .get("message")
                .and_then(|entry| entry.as_object())
                .and_then(|entries| entries.get("usage"))
            {
                return parse_openai_usage(usage);
            }
            None
        }
        Protocol::Anthropic => {
            let object = value.as_object()?;
            if let Some(message) = object.get("message") {
                if let Some(usage) = message.get("usage") {
                    return parse_anthropic_usage(usage);
                }
            }
            object.get("usage").and_then(parse_anthropic_usage)
        }
        Protocol::Gemini => {
            let object = value.as_object()?;
            object.get("usageMetadata").and_then(parse_gemini_usage)
        }
    }
}

fn extract_usage_from_openai(object: &Map<String, Value>) -> Option<TokenUsage> {
    object.get("usage").and_then(parse_openai_usage)
}

fn parse_openai_usage(value: &Value) -> Option<TokenUsage> {
    let entries = value.as_object()?;
    Some(TokenUsage {
        input_tokens: entries
            .get("prompt_tokens")
            .and_then(|entry| entry.as_u64())
            .unwrap_or(0),
        output_tokens: entries
            .get("completion_tokens")
            .and_then(|entry| entry.as_u64())
            .unwrap_or(0),
    })
}

fn parse_anthropic_usage(value: &Value) -> Option<TokenUsage> {
    let entries = value.as_object()?;
    Some(TokenUsage {
        input_tokens: entries
            .get("input_tokens")
            .and_then(|entry| entry.as_u64())
            .unwrap_or(0),
        output_tokens: entries
            .get("output_tokens")
            .and_then(|entry| entry.as_u64())
            .unwrap_or(0),
    })
}

fn parse_gemini_usage(value: &Value) -> Option<TokenUsage> {
    let entries = value.as_object()?;
    Some(TokenUsage {
        input_tokens: entries
            .get("promptTokenCount")
            .and_then(|entry| entry.as_u64())
            .unwrap_or(0),
        output_tokens: entries
            .get("candidatesTokenCount")
            .and_then(|entry| entry.as_u64())
            .unwrap_or(0),
    })
}

pub fn error_body(protocol: Protocol, status: u16, code: &str, message: &str) -> Value {
    match protocol {
        Protocol::Openai => json!({
            "error": {
                "message": message,
                "type": if status >= 500 { "server_error" } else { "invalid_request_error" },
                "code": code,
            }
        }),
        Protocol::Anthropic => json!({
            "type": "error",
            "error": {
                "type": if status >= 500 { "api_error" } else { "invalid_request_error" },
                "message": message,
                "code": code,
            }
        }),
        Protocol::Gemini => json!({
            "error": {
                "code": status,
                "message": message,
                "status": gemini_status(status),
                "details": [{"reason": code}],
            }
        }),
    }
}

fn gemini_status(status: u16) -> &'static str {
    match status {
        400 => "INVALID_ARGUMENT",
        401 => "UNAUTHENTICATED",
        403 => "PERMISSION_DENIED",
        404 => "NOT_FOUND",
        413 => "OUT_OF_RANGE",
        429 => "RESOURCE_EXHAUSTED",
        500 => "INTERNAL",
        502 | 503 => "UNAVAILABLE",
        504 => "DEADLINE_EXCEEDED",
        _ => "UNKNOWN",
    }
}

pub fn upstream_path(target: Protocol, stream: bool, model: &str) -> String {
    match target {
        Protocol::Openai => "/chat/completions".to_string(),
        Protocol::Anthropic => "/v1/messages".to_string(),
        Protocol::Gemini => {
            let encoded = encode_path_segment(model);
            if stream {
                format!("/models/{encoded}:streamGenerateContent?alt=sse")
            } else {
                format!("/models/{encoded}:generateContent")
            }
        }
    }
}

fn encode_path_segment(value: &str) -> String {
    let mut output = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            output.push(*byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn require_object<'a>(
    value: &'a Value,
    path: &str,
) -> Result<&'a Map<String, Value>, ProtocolError> {
    value
        .as_object()
        .ok_or_else(|| ProtocolError::invalid(format!("{path} must be an object")))
}

fn require_non_empty_string(
    object: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<String, ProtocolError> {
    let value = object
        .get(key)
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .ok_or_else(|| ProtocolError::invalid(format!("{path} must be a non-empty string")))?;
    Ok(value.to_string())
}

fn optional_u32(
    object: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<Option<u32>, ProtocolError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|entry| u32::try_from(entry).ok())
            .map(Some)
            .ok_or_else(|| {
                ProtocolError::invalid(format!("{path} must be a non-negative integer"))
            }),
    }
}

fn optional_f64(
    object: &Map<String, Value>,
    key: &str,
    path: &str,
) -> Result<Option<f64>, ProtocolError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|entry| entry.is_finite())
            .map(Some)
            .ok_or_else(|| ProtocolError::invalid(format!("{path} must be a finite number"))),
    }
}

fn parse_stop(value: Option<&Value>, path: &str) -> Result<Vec<String>, ProtocolError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    if let Some(text) = value.as_str() {
        return Ok(vec![text.to_string()]);
    }
    if let Some(items) = value.as_array() {
        let mut stop = Vec::new();
        for item in items {
            let text = item
                .as_str()
                .ok_or_else(|| ProtocolError::invalid(format!("{path} entries must be strings")))?;
            stop.push(text.to_string());
        }
        return Ok(stop);
    }
    Err(ProtocolError::invalid(format!(
        "{path} must be a string or array"
    )))
}

fn reject_unknown(
    object: &Map<String, Value>,
    allowed: &[&str],
    path: &str,
) -> Result<(), ProtocolError> {
    for key in object.keys() {
        if !allowed.iter().any(|entry| entry == key) {
            return Err(ProtocolError::unsupported(format!(
                "{path}.{key} is not supported"
            )));
        }
    }
    Ok(())
}
