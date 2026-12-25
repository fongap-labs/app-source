use crate::config::Protocol;
use crate::core::protocol::{self, StopReason, TokenUsage};
use crate::privacy::StreamUnmasker;
use rand::RngCore;
use serde_json::{Value, json};
use std::collections::HashMap;

pub struct ConvertedEvent {
    pub bytes: Vec<u8>,
    pub terminal: bool,
}

struct ToolState {
    slot: usize,
    id: Option<String>,
    name: String,
    args: String,
    started: bool,
    emitted_args: usize,
}

pub struct StreamConverter {
    upstream: Protocol,
    inbound: Protocol,
    fallback_model: String,
    started: bool,
    finished: bool,
    terminal_seen: bool,
    response_id: Option<String>,
    model: Option<String>,
    stop_reason: StopReason,
    tools: HashMap<String, ToolState>,
    tool_order: Vec<String>,
    next_slot: usize,
    next_block_index: usize,
    active_text_block: Option<usize>,
    active_thinking_block: Option<usize>,
    current_usage: TokenUsage,
    open_tool_blocks: HashMap<usize, usize>,
    gemini_tool_counter: usize,
}

impl StreamConverter {
    pub fn new(upstream: Protocol, inbound: Protocol, fallback_model: String) -> Self {
        Self {
            upstream,
            inbound,
            fallback_model,
            started: false,
            finished: false,
            terminal_seen: false,
            response_id: None,
            model: None,
            stop_reason: StopReason::EndTurn,
            tools: HashMap::new(),
            tool_order: Vec::new(),
            next_slot: 0,
            next_block_index: 0,
            active_text_block: None,
            active_thinking_block: None,
            current_usage: TokenUsage::default(),
            open_tool_blocks: HashMap::new(),
            gemini_tool_counter: 0,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn finish_if_needed(&mut self, usage: &TokenUsage) -> Vec<u8> {
        if self.terminal_seen && !self.finished {
            self.finish(usage)
        } else {
            Vec::new()
        }
    }

    pub fn handle_event(
        &mut self,
        event: &[u8],
        unmasker: Option<&mut StreamUnmasker>,
        usage: &mut TokenUsage,
    ) -> ConvertedEvent {
        if self.finished {
            return ConvertedEvent {
                bytes: Vec::new(),
                terminal: true,
            };
        }
        let Ok(text) = std::str::from_utf8(event) else {
            return ConvertedEvent {
                bytes: Vec::new(),
                terminal: false,
            };
        };
        let mut data_lines = Vec::new();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if let Some(rest) = line.strip_prefix("data:") {
                let value = rest.strip_prefix(' ').unwrap_or(rest);
                data_lines.push(value.to_string());
            }
        }
        if data_lines.is_empty() {
            return ConvertedEvent {
                bytes: Vec::new(),
                terminal: false,
            };
        }
        let joined = data_lines.join("\n");
        let trimmed = joined.trim();
        if trimmed == "[DONE]" {
            self.terminal_seen = true;
            let bytes = self.finish(usage);
            return ConvertedEvent {
                bytes,
                terminal: true,
            };
        }
        let Ok(mut value) = serde_json::from_str::<Value>(trimmed) else {
            return ConvertedEvent {
                bytes: Vec::new(),
                terminal: false,
            };
        };
        if let Some(reported) = protocol::extract_usage(self.upstream, &value) {
            usage.merge_max(reported);
            self.current_usage = *usage;
        }
        if let Some(unmasker) = unmasker {
            unmasker.unmask_json_event(&mut value);
        }
        let mut out = String::new();
        let terminal = match self.upstream {
            Protocol::Openai => self.process_openai(&value, &mut out),
            Protocol::Anthropic => self.process_anthropic(&value, usage, &mut out),
            Protocol::Gemini => self.process_gemini(&value, &mut out),
        };
        ConvertedEvent {
            bytes: out.into_bytes(),
            terminal,
        }
    }

    fn process_openai(&mut self, value: &Value, out: &mut String) -> bool {
        if let Some(id) = value.get("id").and_then(|entry| entry.as_str()) {
            if self.response_id.is_none() {
                self.response_id = Some(id.to_string());
            }
        }
        if let Some(model) = value.get("model").and_then(|entry| entry.as_str()) {
            if self.model.is_none() {
                self.model = Some(model.to_string());
            }
        }
        let Some(choices) = value.get("choices").and_then(|entry| entry.as_array()) else {
            return false;
        };
        let Some(choice) = choices.first() else {
            return false;
        };
        if let Some(delta) = choice.get("delta") {
            if let Some(content) = delta.get("content").and_then(|entry| entry.as_str()) {
                if !content.is_empty() {
                    self.emit_text(content, out);
                }
            }
            if let Some(reasoning) = delta
                .get("reasoning_content")
                .and_then(|entry| entry.as_str())
            {
                if !reasoning.is_empty() {
                    self.emit_reasoning(reasoning, out);
                }
            }
            if let Some(calls) = delta.get("tool_calls").and_then(|entry| entry.as_array()) {
                for (position, call) in calls.iter().enumerate() {
                    let index = call
                        .get("index")
                        .and_then(|entry| entry.as_u64())
                        .unwrap_or(position as u64);
                    let key = format!("openai:{index}");
                    let id = call.get("id").and_then(|entry| entry.as_str());
                    let function = call.get("function");
                    let name = function
                        .and_then(|entry| entry.get("name"))
                        .and_then(|entry| entry.as_str());
                    let args = function
                        .and_then(|entry| entry.get("arguments"))
                        .and_then(|entry| entry.as_str());
                    self.on_tool_delta(&key, id, name, args, out);
                }
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(|entry| entry.as_str()) {
            self.stop_reason = match reason {
                "length" => StopReason::MaxTokens,
                "tool_calls" | "function_call" => StopReason::ToolUse,
                "content_filter" => StopReason::ContentFilter,
                "stop" => StopReason::EndTurn,
                other => StopReason::Other(other.to_string()),
            };
        }
        false
    }

    fn process_anthropic(&mut self, value: &Value, usage: &TokenUsage, out: &mut String) -> bool {
        let kind = value
            .get("type")
            .and_then(|entry| entry.as_str())
            .unwrap_or("");
        match kind {
            "message_start" => {
                if let Some(message) = value.get("message") {
                    if let Some(id) = message.get("id").and_then(|entry| entry.as_str()) {
                        self.response_id = Some(id.to_string());
                    }
                    if let Some(model) = message.get("model").and_then(|entry| entry.as_str()) {
                        self.model = Some(model.to_string());
                    }
                }
            }
            "content_block_start" => {
                let index = value
                    .get("index")
                    .and_then(|entry| entry.as_u64())
                    .unwrap_or(0);
                if let Some(block) = value.get("content_block") {
                    let block_type = block
                        .get("type")
                        .and_then(|entry| entry.as_str())
                        .unwrap_or("");
                    match block_type {
                        "text" => {
                            if let Some(text) = block.get("text").and_then(|entry| entry.as_str()) {
                                if !text.is_empty() {
                                    self.emit_text(text, out);
                                }
                            }
                        }
                        "thinking" => {
                            if let Some(text) =
                                block.get("thinking").and_then(|entry| entry.as_str())
                            {
                                if !text.is_empty() {
                                    self.emit_reasoning(text, out);
                                }
                            }
                        }
                        "tool_use" => {
                            let key = format!("anthropic:{index}");
                            let id = block.get("id").and_then(|entry| entry.as_str());
                            let name = block.get("name").and_then(|entry| entry.as_str());
                            let args = block
                                .get("input")
                                .filter(|entry| {
                                    entry.as_object().is_some_and(|object| !object.is_empty())
                                })
                                .and_then(|entry| serde_json::to_string(entry).ok());
                            self.on_tool_delta(&key, id, name, args.as_deref(), out);
                        }
                        _ => {}
                    }
                }
            }
            "content_block_delta" => {
                let index = value
                    .get("index")
                    .and_then(|entry| entry.as_u64())
                    .unwrap_or(0);
                if let Some(delta) = value.get("delta") {
                    let delta_type = delta
                        .get("type")
                        .and_then(|entry| entry.as_str())
                        .unwrap_or("");
                    match delta_type {
                        "text_delta" => {
                            if let Some(text) = delta.get("text").and_then(|entry| entry.as_str()) {
                                if !text.is_empty() {
                                    self.emit_text(text, out);
                                }
                            }
                        }
                        "thinking_delta" => {
                            if let Some(text) =
                                delta.get("thinking").and_then(|entry| entry.as_str())
                            {
                                if !text.is_empty() {
                                    self.emit_reasoning(text, out);
                                }
                            }
                        }
                        "input_json_delta" => {
                            if let Some(partial) =
                                delta.get("partial_json").and_then(|entry| entry.as_str())
                            {
                                let key = format!("anthropic:{index}");
                                self.on_tool_delta(&key, None, None, Some(partial), out);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "message_delta" => {
                if let Some(reason) = value
                    .get("delta")
                    .and_then(|entry| entry.get("stop_reason"))
                    .and_then(|entry| entry.as_str())
                {
                    self.stop_reason = match reason {
                        "max_tokens" => StopReason::MaxTokens,
                        "tool_use" => StopReason::ToolUse,
                        "stop_sequence" => StopReason::StopSequence,
                        "refusal" => StopReason::Safety,
                        "end_turn" => StopReason::EndTurn,
                        other => StopReason::Other(other.to_string()),
                    };
                }
            }
            "message_stop" => {
                self.terminal_seen = true;
                out.push_str(&String::from_utf8_lossy(&self.finish(usage)));
                return true;
            }
            _ => {}
        }
        false
    }

    fn process_gemini(&mut self, value: &Value, out: &mut String) -> bool {
        if let Some(model) = value.get("modelVersion").and_then(|entry| entry.as_str()) {
            if self.model.is_none() {
                self.model = Some(model.to_string());
            }
        }
        if let Some(id) = value.get("responseId").and_then(|entry| entry.as_str()) {
            if self.response_id.is_none() {
                self.response_id = Some(id.to_string());
            }
        }
        let mut terminal = false;
        if let Some(candidate) = value
            .get("candidates")
            .and_then(|entry| entry.as_array())
            .and_then(|candidates| candidates.first())
        {
            if let Some(parts) = candidate
                .get("content")
                .and_then(|entry| entry.get("parts"))
                .and_then(|entry| entry.as_array())
            {
                for part in parts {
                    if let Some(text) = part.get("text").and_then(|entry| entry.as_str()) {
                        if part
                            .get("thought")
                            .and_then(|entry| entry.as_bool())
                            .unwrap_or(false)
                        {
                            self.emit_reasoning(text, out);
                        } else {
                            self.emit_text(text, out);
                        }
                    } else if let Some(call) = part.get("functionCall") {
                        let name = call
                            .get("name")
                            .and_then(|entry| entry.as_str())
                            .unwrap_or("");
                        let id = call.get("id").and_then(|entry| entry.as_str());
                        let args = call
                            .get("args")
                            .and_then(|entry| serde_json::to_string(entry).ok());
                        let key = format!("gemini:{}", self.gemini_tool_counter);
                        self.gemini_tool_counter += 1;
                        self.on_tool_delta(&key, id, Some(name), args.as_deref(), out);
                    }
                }
            }
            if let Some(reason) = candidate
                .get("finishReason")
                .and_then(|entry| entry.as_str())
            {
                self.stop_reason = match reason {
                    "MAX_TOKENS" => StopReason::MaxTokens,
                    "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" => {
                        StopReason::Safety
                    }
                    "STOP" => StopReason::EndTurn,
                    other => StopReason::Other(other.to_string()),
                };
                self.terminal_seen = true;
                terminal = true;
            }
        }
        terminal
    }

    fn ensure_started(&mut self, out: &mut String, usage: &TokenUsage) {
        if self.started {
            return;
        }
        self.started = true;
        let effective_usage =
            if usage.total() > 0 || usage.input_tokens > 0 || usage.output_tokens > 0 {
                *usage
            } else {
                self.current_usage
            };
        match self.inbound {
            Protocol::Openai => {
                let id = self.ensure_id("chatcmpl-");
                let model = self.model_name();
                let chunk = json!({
                    "id": id,
                    "object": "chat.completion.chunk",
                    "created": crate::storage::now_millis() / 1000,
                    "model": model,
                    "choices": [{"index": 0, "delta": {"role": "assistant"}, "finish_reason": null}],
                });
                out.push_str(&format!("data: {chunk}\n\n"));
            }
            Protocol::Anthropic => {
                let id = self.ensure_id("msg_");
                let model = self.model_name();
                let event = json!({
                    "type": "message_start",
                    "message": {
                        "id": id,
                        "type": "message",
                        "role": "assistant",
                        "model": model,
                        "content": [],
                        "stop_reason": null,
                        "stop_sequence": null,
                        "usage": {"input_tokens": effective_usage.input_tokens, "output_tokens": 0},
                    }
                });
                write_anthropic_event(out, "message_start", &event);
            }
            Protocol::Gemini => {}
        }
    }

    fn ensure_id(&mut self, prefix: &str) -> String {
        if let Some(id) = &self.response_id {
            return id.clone();
        }
        let id = format!("{prefix}{}", random_hex(8));
        self.response_id = Some(id.clone());
        id
    }

    fn model_name(&self) -> String {
        self.model
            .clone()
            .unwrap_or_else(|| self.fallback_model.clone())
    }

    fn emit_text(&mut self, text: &str, out: &mut String) {
        if text.is_empty() {
            return;
        }
        self.ensure_started(out, &TokenUsage::default());
        match self.inbound {
            Protocol::Openai => {
                let id = self.ensure_id("chatcmpl-");
                let model = self.model_name();
                let chunk = json!({
                    "id": id,
                    "object": "chat.completion.chunk",
                    "created": crate::storage::now_millis() / 1000,
                    "model": model,
                    "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}],
                });
                out.push_str(&format!("data: {chunk}\n\n"));
            }
            Protocol::Anthropic => {
                self.close_thinking_block(out);
                let index = match self.active_text_block {
                    Some(index) => index,
                    None => {
                        let index = self.next_block_index;
                        self.next_block_index += 1;
                        let event = json!({"type":"content_block_start","index":index,"content_block":{"type":"text","text":""}});
                        write_anthropic_event(out, "content_block_start", &event);
                        self.active_text_block = Some(index);
                        index
                    }
                };
                let event = json!({"type":"content_block_delta","index":index,"delta":{"type":"text_delta","text":text}});
                write_anthropic_event(out, "content_block_delta", &event);
            }
            Protocol::Gemini => {
                let chunk = json!({
                    "candidates": [{
                        "content": {"role": "model", "parts": [{"text": text}]},
                        "index": 0,
                    }],
                    "modelVersion": self.model_name(),
                });
                out.push_str(&format!("data: {chunk}\n\n"));
            }
        }
    }

    fn emit_reasoning(&mut self, text: &str, out: &mut String) {
        if text.is_empty() {
            return;
        }
        self.ensure_started(out, &TokenUsage::default());
        match self.inbound {
            Protocol::Openai => {
                let id = self.ensure_id("chatcmpl-");
                let model = self.model_name();
                let chunk = json!({
                    "id": id,
                    "object": "chat.completion.chunk",
                    "created": crate::storage::now_millis() / 1000,
                    "model": model,
                    "choices": [{"index": 0, "delta": {"reasoning_content": text}, "finish_reason": null}],
                });
                out.push_str(&format!("data: {chunk}\n\n"));
            }
            Protocol::Anthropic => {
                self.close_text_block(out);
                let index = match self.active_thinking_block {
                    Some(index) => index,
                    None => {
                        let index = self.next_block_index;
                        self.next_block_index += 1;
                        let event = json!({"type":"content_block_start","index":index,"content_block":{"type":"thinking","thinking":""}});
                        write_anthropic_event(out, "content_block_start", &event);
                        self.active_thinking_block = Some(index);
                        index
                    }
                };
                let event = json!({"type":"content_block_delta","index":index,"delta":{"type":"thinking_delta","thinking":text}});
                write_anthropic_event(out, "content_block_delta", &event);
            }
            Protocol::Gemini => {
                let chunk = json!({
                    "candidates": [{
                        "content": {"role": "model", "parts": [{"text": text, "thought": true}]},
                        "index": 0,
                    }],
                    "modelVersion": self.model_name(),
                });
                out.push_str(&format!("data: {chunk}\n\n"));
            }
        }
    }

    fn close_text_block(&mut self, out: &mut String) {
        if self.inbound != Protocol::Anthropic {
            return;
        }
        if let Some(index) = self.active_text_block.take() {
            let event = json!({"type":"content_block_stop","index":index});
            write_anthropic_event(out, "content_block_stop", &event);
        }
    }

    fn close_thinking_block(&mut self, out: &mut String) {
        if self.inbound != Protocol::Anthropic {
            return;
        }
        if let Some(index) = self.active_thinking_block.take() {
            let event = json!({"type":"content_block_stop","index":index});
            write_anthropic_event(out, "content_block_stop", &event);
        }
    }

    fn on_tool_delta(
        &mut self,
        key: &str,
        id: Option<&str>,
        name: Option<&str>,
        args: Option<&str>,
        out: &mut String,
    ) {
        if !self.tools.contains_key(key) {
            let slot = self.next_slot;
            self.next_slot += 1;
            self.tool_order.push(key.to_string());
            self.tools.insert(
                key.to_string(),
                ToolState {
                    slot,
                    id: None,
                    name: String::new(),
                    args: String::new(),
                    started: false,
                    emitted_args: 0,
                },
            );
        }
        let slot;
        let mut should_start = false;
        let mut fragment = String::new();
        let mut initial_name = String::new();
        let mut initial_id = String::new();
        {
            let state = self.tools.get_mut(key).expect("tool state");
            if state.id.is_none() {
                if let Some(id) = id.filter(|value| !value.is_empty()) {
                    state.id = Some(id.to_string());
                }
            }
            if state.name.is_empty() {
                if let Some(name) = name.filter(|value| !value.is_empty()) {
                    state.name = name.to_string();
                }
            }
            if let Some(args) = args {
                if !args.is_empty() {
                    state.args.push_str(args);
                    if state.started {
                        fragment = args.to_string();
                    }
                }
            }
            slot = state.slot;
            if !state.started && !state.name.is_empty() {
                should_start = true;
                initial_name = state.name.clone();
                initial_id = state
                    .id
                    .clone()
                    .unwrap_or_else(|| format!("call_{}_{}", slot, random_hex(4)));
                state.id = Some(initial_id.clone());
                state.started = true;
                state.emitted_args = state.args.len();
            }
        }
        match self.inbound {
            Protocol::Openai => {
                self.ensure_started(out, &TokenUsage::default());
                let chunk_id = self.ensure_id("chatcmpl-");
                let model = self.model_name();
                if should_start {
                    let state = self.tools.get(key).expect("tool state");
                    let chunk = json!({
                        "id": chunk_id,
                        "object": "chat.completion.chunk",
                        "created": crate::storage::now_millis() / 1000,
                        "model": model,
                        "choices": [{
                            "index": 0,
                            "delta": {
                                "tool_calls": [{
                                    "index": slot,
                                    "id": initial_id,
                                    "type": "function",
                                    "function": {"name": initial_name, "arguments": state.args},
                                }]
                            },
                            "finish_reason": null
                        }],
                    });
                    out.push_str(&format!("data: {chunk}\n\n"));
                } else if !fragment.is_empty() {
                    let chunk = json!({
                        "id": chunk_id,
                        "object": "chat.completion.chunk",
                        "created": crate::storage::now_millis() / 1000,
                        "model": model,
                        "choices": [{
                            "index": 0,
                            "delta": {
                                "tool_calls": [{"index": slot, "function": {"arguments": fragment}}]
                            },
                            "finish_reason": null
                        }],
                    });
                    out.push_str(&format!("data: {chunk}\n\n"));
                }
            }
            Protocol::Anthropic => {
                self.ensure_started(out, &TokenUsage::default());
                if should_start {
                    self.close_text_block(out);
                    self.close_thinking_block(out);
                    let block_index = self.next_block_index;
                    self.next_block_index += 1;
                    self.open_tool_blocks.insert(slot, block_index);
                    let event = json!({
                        "type": "content_block_start",
                        "index": block_index,
                        "content_block": {"type": "tool_use", "id": initial_id, "name": initial_name, "input": {}},
                    });
                    write_anthropic_event(out, "content_block_start", &event);
                    let state = self.tools.get(key).expect("tool state");
                    if !state.args.is_empty() {
                        let delta = json!({"type":"content_block_delta","index":block_index,"delta":{"type":"input_json_delta","partial_json":state.args}});
                        write_anthropic_event(out, "content_block_delta", &delta);
                    }
                } else if !fragment.is_empty() {
                    if let Some(block_index) = self.open_tool_blocks.get(&slot).copied() {
                        let delta = json!({"type":"content_block_delta","index":block_index,"delta":{"type":"input_json_delta","partial_json":fragment}});
                        write_anthropic_event(out, "content_block_delta", &delta);
                    }
                }
            }
            Protocol::Gemini => {}
        }
    }

    fn finish(&mut self, usage: &TokenUsage) -> Vec<u8> {
        if self.finished {
            return Vec::new();
        }
        self.finished = true;
        let mut out = String::new();
        self.ensure_started(&mut out, usage);
        match self.inbound {
            Protocol::Openai => {
                let id = self.ensure_id("chatcmpl-");
                let model = self.model_name();
                let finish_reason = match &self.stop_reason {
                    StopReason::EndTurn | StopReason::StopSequence | StopReason::Other(_) => "stop",
                    StopReason::MaxTokens => "length",
                    StopReason::ToolUse => "tool_calls",
                    StopReason::Safety | StopReason::ContentFilter => "content_filter",
                };
                let final_chunk = json!({
                    "id": id,
                    "object": "chat.completion.chunk",
                    "created": crate::storage::now_millis() / 1000,
                    "model": model,
                    "choices": [{"index": 0, "delta": {}, "finish_reason": finish_reason}],
                });
                out.push_str(&format!("data: {final_chunk}\n\n"));
                let usage_chunk = json!({
                    "id": id,
                    "object": "chat.completion.chunk",
                    "created": crate::storage::now_millis() / 1000,
                    "model": model,
                    "choices": [],
                    "usage": {
                        "prompt_tokens": usage.input_tokens,
                        "completion_tokens": usage.output_tokens,
                        "total_tokens": usage.total(),
                    }
                });
                out.push_str(&format!("data: {usage_chunk}\n\n"));
                out.push_str("data: [DONE]\n\n");
            }
            Protocol::Anthropic => {
                self.close_text_block(&mut out);
                self.close_thinking_block(&mut out);
                let mut blocks: Vec<usize> = self.open_tool_blocks.values().copied().collect();
                blocks.sort_unstable();
                for index in blocks {
                    let event = json!({"type":"content_block_stop","index":index});
                    write_anthropic_event(&mut out, "content_block_stop", &event);
                }
                self.open_tool_blocks.clear();
                let stop_reason = match &self.stop_reason {
                    StopReason::EndTurn | StopReason::Other(_) => "end_turn",
                    StopReason::MaxTokens => "max_tokens",
                    StopReason::ToolUse => "tool_use",
                    StopReason::StopSequence => "stop_sequence",
                    StopReason::Safety | StopReason::ContentFilter => "refusal",
                };
                let delta = json!({
                    "type": "message_delta",
                    "delta": {"stop_reason": stop_reason, "stop_sequence": null},
                    "usage": {
                        "input_tokens": usage.input_tokens,
                        "output_tokens": usage.output_tokens,
                    },
                });
                write_anthropic_event(&mut out, "message_delta", &delta);
                let stop = json!({"type":"message_stop"});
                write_anthropic_event(&mut out, "message_stop", &stop);
            }
            Protocol::Gemini => {
                let mut parts = Vec::new();
                for key in &self.tool_order {
                    if let Some(state) = self.tools.get(key) {
                        let args: Value = if state.args.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&state.args)
                                .unwrap_or_else(|_| json!({"raw": state.args}))
                        };
                        parts.push(json!({"functionCall": {"name": state.name, "args": args}}));
                    }
                }
                let finish_reason = match &self.stop_reason {
                    StopReason::MaxTokens => "MAX_TOKENS",
                    StopReason::Safety | StopReason::ContentFilter => "SAFETY",
                    StopReason::EndTurn | StopReason::ToolUse | StopReason::StopSequence => "STOP",
                    StopReason::Other(value) => value.as_str(),
                };
                let chunk = json!({
                    "candidates": [{
                        "content": {"role": "model", "parts": parts},
                        "finishReason": finish_reason,
                        "index": 0,
                    }],
                    "usageMetadata": {
                        "promptTokenCount": usage.input_tokens,
                        "candidatesTokenCount": usage.output_tokens,
                        "totalTokenCount": usage.total(),
                    },
                    "modelVersion": self.model_name(),
                });
                out.push_str(&format!("data: {chunk}\n\n"));
            }
        }
        out.into_bytes()
    }
}

fn write_anthropic_event(out: &mut String, event_name: &str, value: &Value) {
    out.push_str(&format!("event: {event_name}\ndata: {value}\n\n"));
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buffer);
    hex::encode(buffer)
}
