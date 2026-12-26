use crate::config::Protocol;
use crate::core::protocol::{self, TokenUsage};
use crate::privacy::StreamUnmasker;
use serde_json::Value;

pub struct SseBuffer {
    buffer: Vec<u8>,
    max_event_bytes: usize,
}

impl SseBuffer {
    pub fn new(max_event_bytes: usize) -> Self {
        Self {
            buffer: Vec::new(),
            max_event_bytes,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Vec<u8>>, SseError> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(boundary) = find_event_boundary(&self.buffer) {
            let event = self.buffer[..boundary].to_vec();
            self.buffer.drain(..boundary);
            events.push(event);
        }
        if self.buffer.len() > self.max_event_bytes {
            return Err(SseError::TooLarge);
        }
        Ok(events)
    }

    pub fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buffer)
    }
}

#[derive(Debug)]
pub enum SseError {
    TooLarge,
}

fn find_event_boundary(buffer: &[u8]) -> Option<usize> {
    let mut start = 0usize;
    while start < buffer.len() {
        let relative = buffer[start..].iter().position(|byte| *byte == b'\n')?;
        let line_end = start + relative;
        let next = line_end + 1;
        let mut content_end = line_end;
        if content_end > start && buffer[content_end - 1] == b'\r' {
            content_end -= 1;
        }
        if content_end == start {
            return Some(next);
        }
        start = next;
    }
    None
}

pub struct ProcessedEvent {
    pub bytes: Vec<u8>,
    pub terminal: bool,
}

pub fn process_event(
    event: &[u8],
    protocol: Protocol,
    unmasker: Option<&mut StreamUnmasker>,
    usage: &mut TokenUsage,
) -> ProcessedEvent {
    let Ok(text) = std::str::from_utf8(event) else {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal: false,
        };
    };
    let mut data_lines = Vec::new();
    let mut line_iter = text.split_inclusive('\n');
    for line in &mut line_iter {
        let content = line.trim_end_matches('\n').trim_end_matches('\r');
        if let Some(rest) = content.strip_prefix("data:") {
            let value = rest.strip_prefix(' ').unwrap_or(rest);
            data_lines.push(value.to_string());
        }
    }
    if data_lines.is_empty() {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal: false,
        };
    }
    let joined = data_lines.join("\n");
    let trimmed = joined.trim();
    if trimmed == "[DONE]" {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal: true,
        };
    }
    let Ok(mut value) = serde_json::from_str::<Value>(trimmed) else {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal: false,
        };
    };
    if let Some(reported) = protocol::extract_usage(protocol, &value) {
        usage.merge_max(reported);
    }
    let terminal = is_terminal_event(protocol, &value);
    let Some(unmasker) = unmasker else {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal,
        };
    };
    unmasker.unmask_json_event(&mut value);
    let Ok(serialized) = serde_json::to_string(&value) else {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal,
        };
    };
    let mut output = String::new();
    let mut replaced = false;
    for line in text.split_inclusive('\n') {
        let ending = if let Some(stripped) = line.strip_suffix("\r\n") {
            let _ = stripped;
            "\r\n"
        } else if line.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let content = if ending.is_empty() {
            line
        } else {
            &line[..line.len() - ending.len()]
        };
        if content.starts_with("data:") {
            if !replaced {
                output.push_str("data: ");
                output.push_str(&serialized);
                output.push_str(ending);
                replaced = true;
            }
            continue;
        }
        output.push_str(line);
    }
    ProcessedEvent {
        bytes: output.into_bytes(),
        terminal,
    }
}

pub fn process_responses_event(
    event: &[u8],
    unmasker: Option<&mut StreamUnmasker>,
    usage: &mut TokenUsage,
) -> ProcessedEvent {
    let Ok(text) = std::str::from_utf8(event) else {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal: false,
        };
    };
    let data = text
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n");
    if data == "[DONE]" {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal: true,
        };
    }
    let Ok(mut value) = serde_json::from_str::<Value>(data.trim()) else {
        return ProcessedEvent {
            bytes: event.to_vec(),
            terminal: false,
        };
    };
    let event_type = value.get("type").and_then(Value::as_str).unwrap_or_default();
    if event_type == "response.completed" {
        if let Some(reported) = value
            .get("response")
            .and_then(|response| response.get("usage"))
            .and_then(|usage| usage.as_object())
        {
            let input_tokens = reported
                .get("input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or_default() as u64;
            let output_tokens = reported
                .get("output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or_default() as u64;
            usage.merge_max(TokenUsage {
                input_tokens,
                output_tokens,
            });
        }
    }
    let terminal = matches!(
        event_type,
        "response.completed" | "response.failed" | "response.incomplete"
    );
    if let Some(unmasker) = unmasker {
        unmasker.unmask_json_event(&mut value);
        if let Ok(serialized) = serde_json::to_string(&value) {
            let mut output = String::new();
            let mut replaced = false;
            for line in text.split_inclusive('\n') {
                let ending = if line.ends_with("\r\n") {
                    "\r\n"
                } else if line.ends_with('\n') {
                    "\n"
                } else {
                    ""
                };
                let content = if ending.is_empty() {
                    line
                } else {
                    &line[..line.len() - ending.len()]
                };
                if content.starts_with("data:") {
                    if !replaced {
                        output.push_str("data: ");
                        output.push_str(&serialized);
                        output.push_str(ending);
                        replaced = true;
                    }
                    continue;
                }
                output.push_str(line);
            }
            return ProcessedEvent {
                bytes: output.into_bytes(),
                terminal,
            };
        }
    }
    ProcessedEvent {
        bytes: event.to_vec(),
        terminal,
    }
}

fn is_terminal_event(protocol: Protocol, value: &Value) -> bool {
    match protocol {
        Protocol::Openai => false,
        Protocol::Anthropic => {
            value.get("type").and_then(|entry| entry.as_str()) == Some("message_stop")
        }
        Protocol::Gemini => value
            .get("candidates")
            .and_then(|entry| entry.as_array())
            .is_some_and(|candidates| {
                candidates.iter().any(|candidate| {
                    candidate
                        .get("finishReason")
                        .and_then(|entry| entry.as_str())
                        .is_some()
                })
            }),
    }
}

pub fn error_event(protocol: Protocol, code: &str, message: &str) -> Vec<u8> {
    let payload = match protocol {
        Protocol::Openai => serde_json::json!({
            "error": {
                "message": message,
                "type": "server_error",
                "code": code,
            }
        }),
        Protocol::Anthropic => serde_json::json!({
            "type": "error",
            "error": {
                "type": "api_error",
                "message": message,
                "code": code,
            }
        }),
        Protocol::Gemini => serde_json::json!({
            "error": {
                "code": 502,
                "message": message,
                "status": "UNAVAILABLE",
                "details": [{"reason": code}],
            }
        }),
    };
    let serialized = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
    match protocol {
        Protocol::Anthropic => format!("event: error\ndata: {serialized}\n\n").into_bytes(),
        _ => format!("data: {serialized}\n\n").into_bytes(),
    }
}
