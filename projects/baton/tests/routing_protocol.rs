mod common;

use baton::config::{Config, Protocol};
use baton::core::protocol::{
    self, CanonicalMessage, CanonicalRequest, CanonicalTool, CanonicalToolChoice, MessageRole,
    ParseOptions, Part, ResponsePart, StopReason, TokenUsage,
};
use baton::forward::sse::{SseBuffer, process_event};
use common::TempDir;
use serde_json::{Value, json};

fn config_from(value: Value) -> Config {
    Config::from_value(value).expect("config")
}

#[test]
fn routing_is_deterministic_and_model_aliases_resolve() {
    let config = config_from(json!({
        "schema_version": 1,
        "model_aliases": {"fast": "gpt-mini"},
        "models": [{"id": "gpt-mini", "aliases": ["mini"]}],
        "upstreams": [
            {"id": "b", "protocol": "openai", "base_url": "http://127.0.0.1:1/v1", "models": ["gpt-mini"], "priority": 10, "weight": 5},
            {"id": "a", "protocol": "openai", "base_url": "http://127.0.0.1:2/v1", "models": ["gpt-mini"], "priority": 10, "weight": 5},
            {"id": "c", "protocol": "openai", "base_url": "http://127.0.0.1:3/v1", "models": ["gpt-mini"], "priority": 5, "weight": 1}
        ]
    }));
    let router = baton::core::routing::RuntimeRouter::new();
    let preview = router.route_preview(&config, "fast", None);
    assert_eq!(preview.decision, "route");
    assert_eq!(preview.primary.as_deref(), Some("c"));
    assert_eq!(preview.fallbacks, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(config.resolve_model("mini"), "gpt-mini");
    assert_eq!(config.resolve_model("fast"), "gpt-mini");
}

#[test]
fn entitlements_deny_without_required_capability() {
    let config = config_from(json!({
        "schema_version": 1,
        "entitlements": {
            "member": {"status": "active", "planId": "free"},
            "plans": {"free": {"id": "free", "capabilities": ["api-gateway"]}}
        },
        "upstreams": [{"id": "a", "protocol": "openai", "base_url": "http://127.0.0.1:1/v1", "models": ["m"]}]
    }));
    let router = baton::core::routing::RuntimeRouter::new();
    let preview = router.route_preview(&config, "m", None);
    assert_eq!(preview.decision, "deny");
    assert_eq!(preview.reason.as_deref(), Some("missing-entitlement"));
}

#[test]
fn openai_request_converts_to_anthropic_and_back() {
    let body = json!({
        "model": "gpt-mini",
        "messages": [
            {"role": "system", "content": "be concise"},
            {"role": "user", "content": "hello"}
        ],
        "max_tokens": 128,
        "temperature": 0.2,
        "tools": [{"type": "function", "function": {"name": "lookup", "description": "find", "parameters": {"type": "object", "properties": {}}}}]
    });
    let canonical =
        protocol::parse_request(Protocol::Openai, &body, ParseOptions::default()).expect("parse");
    let anthropic =
        protocol::encode_request(Protocol::Anthropic, &canonical, "claude").expect("encode");
    assert_eq!(anthropic["model"], "claude");
    assert_eq!(anthropic["max_tokens"], 128);
    assert_eq!(anthropic["system"], "be concise");
    assert_eq!(anthropic["messages"][0]["role"], "user");
    assert_eq!(anthropic["tools"][0]["name"], "lookup");

    let response = json!({
        "id": "msg_1",
        "type": "message",
        "role": "assistant",
        "model": "claude",
        "content": [{"type": "text", "text": "hi"}, {"type": "tool_use", "id": "toolu_1", "name": "lookup", "input": {"q": "x"}}],
        "stop_reason": "tool_use",
        "usage": {"input_tokens": 10, "output_tokens": 4}
    });
    let canonical_response =
        protocol::parse_response(Protocol::Anthropic, &response).expect("parse response");
    assert_eq!(
        canonical_response.usage,
        TokenUsage {
            input_tokens: 10,
            output_tokens: 4
        }
    );
    assert_eq!(canonical_response.stop_reason, StopReason::ToolUse);
    let openai = protocol::encode_response(Protocol::Openai, &canonical_response, "gpt-mini")
        .expect("encode response");
    assert_eq!(openai["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(
        openai["choices"][0]["message"]["tool_calls"][0]["function"]["name"],
        "lookup"
    );
    assert_eq!(openai["usage"]["prompt_tokens"], 10);
}

#[test]
fn anthropic_request_converts_to_gemini() {
    let body = json!({
        "model": "claude",
        "max_tokens": 64,
        "system": "system prompt",
        "messages": [
            {"role": "user", "content": [
                {"type": "text", "text": "hi"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "YWJj"}}
            ]},
            {"role": "assistant", "content": [
                {"type": "tool_use", "id": "toolu_1", "name": "lookup", "input": {"q": "x"}}
            ]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "toolu_1", "content": "result"}
            ]}
        ]
    });
    let canonical = protocol::parse_request(Protocol::Anthropic, &body, ParseOptions::default())
        .expect("parse");
    let gemini =
        protocol::encode_request(Protocol::Gemini, &canonical, "gemini-pro").expect("encode");
    assert_eq!(
        gemini["systemInstruction"]["parts"][0]["text"],
        "system prompt"
    );
    assert_eq!(
        gemini["contents"][0]["parts"][1]["inlineData"]["mimeType"],
        "image/png"
    );
    assert_eq!(
        gemini["contents"][1]["parts"][0]["functionCall"]["name"],
        "lookup"
    );
    assert_eq!(
        gemini["contents"][2]["parts"][0]["functionResponse"]["name"],
        "lookup"
    );
}

#[test]
fn unsupported_cross_protocol_fields_fail_closed() {
    let body = json!({
        "model": "m",
        "messages": [{"role": "user", "content": "hi"}],
        "response_format": {"type": "json_object"},
        "unknown_field": true
    });
    let error =
        protocol::parse_request(Protocol::Openai, &body, ParseOptions::default()).unwrap_err();
    assert_eq!(error.code, "UNSUPPORTED_FEATURE");
    let body = json!({
        "model": "m",
        "messages": [{"role": "user", "content": "hi"}],
        "response_format": {"type": "json_object"}
    });
    let canonical =
        protocol::parse_request(Protocol::Openai, &body, ParseOptions::default()).expect("parse");
    let error = protocol::encode_request(Protocol::Anthropic, &canonical, "claude").unwrap_err();
    assert_eq!(error.code, "UNSUPPORTED_FEATURE");
}

#[test]
fn canonical_request_round_trip_preserves_tools_and_strings() {
    let request = CanonicalRequest {
        model: "m".to_string(),
        system: vec!["sys".to_string()],
        messages: vec![
            CanonicalMessage {
                role: MessageRole::User,
                parts: vec![Part::Text {
                    text: "hello".to_string(),
                }],
            },
            CanonicalMessage {
                role: MessageRole::Assistant,
                parts: vec![
                    Part::Text {
                        text: "calling".to_string(),
                    },
                    Part::ToolUse {
                        id: "call_1".to_string(),
                        name: "lookup".to_string(),
                        input: json!({"q": "x"}),
                    },
                ],
            },
            CanonicalMessage {
                role: MessageRole::User,
                parts: vec![Part::ToolResult {
                    tool_use_id: "call_1".to_string(),
                    name: Some("lookup".to_string()),
                    content: "ok".to_string(),
                    is_error: false,
                }],
            },
        ],
        tools: vec![CanonicalTool {
            name: "lookup".to_string(),
            description: Some("find".to_string()),
            input_schema: json!({"type":"object","properties":{"q":{"type":"string"}}}),
        }],
        tool_choice: Some(CanonicalToolChoice::Auto),
        max_tokens: Some(32),
        temperature: Some(0.1),
        top_p: None,
        stop: vec!["END".to_string()],
        stream: false,
        response_format: None,
    };
    for protocol in [Protocol::Openai, Protocol::Anthropic, Protocol::Gemini] {
        let encoded = protocol::encode_request(protocol, &request, "m").expect("encode");
        let parsed = protocol::parse_request(
            protocol,
            &encoded,
            ParseOptions {
                model_hint: Some("m"),
                stream_hint: Some(false),
            },
        )
        .expect("parse");
        assert_eq!(parsed.system, request.system);
        assert_eq!(parsed.tools.len(), 1);
        assert_eq!(parsed.messages.len(), request.messages.len());
        assert_eq!(parsed.messages[1].parts.len(), 2);
        let last = parsed.messages.last().unwrap();
        assert!(
            last.parts
                .iter()
                .any(|part| matches!(part, Part::ToolResult { content, .. } if content == "ok"))
        );
    }
}

#[test]
fn gemini_response_converts_to_openai() {
    let response = json!({
        "candidates": [{
            "content": {"role": "model", "parts": [{"text": "hello"}, {"functionCall": {"name": "lookup", "args": {"q": "x"}}}]},
            "finishReason": "MAX_TOKENS"
        }],
        "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 3, "totalTokenCount": 10},
        "modelVersion": "gemini-pro"
    });
    let canonical = protocol::parse_response(Protocol::Gemini, &response).expect("parse");
    assert_eq!(canonical.stop_reason, StopReason::MaxTokens);
    assert_eq!(canonical.usage.total(), 10);
    let openai =
        protocol::encode_response(Protocol::Openai, &canonical, "gemini-pro").expect("encode");
    assert_eq!(openai["choices"][0]["finish_reason"], "length");
    assert_eq!(openai["usage"]["total_tokens"], 10);
    assert!(
        canonical
            .content
            .iter()
            .any(|part| matches!(part, ResponsePart::ToolCall { name, .. } if name == "lookup"))
    );
}

#[test]
fn sse_buffer_and_unmasking_preserve_events() {
    let mut buffer = SseBuffer::new(1024 * 1024);
    let events = buffer
        .push(b"data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\ndata: [DONE]\n\n")
        .expect("split");
    assert_eq!(events.len(), 2);
    let mut usage = TokenUsage::default();
    let done = process_event(&events[1], Protocol::Openai, None, &mut usage);
    assert!(done.terminal);
    assert_eq!(done.bytes, b"data: [DONE]\n\n");
}

#[test]
fn stream_converter_decodes_gemini_to_openai() {
    let mut terminal = false;
    let mut text = String::new();
    let mut converter = baton::forward::convert::StreamConverter::new(
        baton::config::Protocol::Gemini,
        baton::config::Protocol::Openai,
        "gemini".to_string(),
    );
    let mut usage = baton::core::protocol::TokenUsage::default();
    let first = converter.handle_event(
        b"data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"from gemini\"}]}}]}\n\n",
        None,
        &mut usage,
    );
    terminal = terminal || first.terminal;
    text.push_str(&String::from_utf8_lossy(&first.bytes));
    let second = converter.handle_event(
        b"data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":5,\"candidatesTokenCount\":2,\"totalTokenCount\":7}}\n\n",
        None,
        &mut usage,
    );
    terminal = terminal || second.terminal;
    text.push_str(&String::from_utf8_lossy(&second.bytes));
    let final_bytes = converter.finish_if_needed(&usage);
    text.push_str(&String::from_utf8_lossy(&final_bytes));
    assert!(terminal);
    assert!(text.contains("from gemini"));
    assert!(text.contains("\"finish_reason\":\"stop\""));
    assert!(text.contains("\"prompt_tokens\":5"));
    assert!(text.contains("data: [DONE]"));
    assert_eq!(usage.input_tokens, 5);
    assert_eq!(usage.output_tokens, 2);
}

#[test]
fn config_save_creates_backup() {
    let temp = TempDir::new("config-save");
    let path = temp.write_file(
        "config.json",
        &serde_json::to_string(&Config::default()).unwrap(),
    );
    let mut config = Config::default();
    config.routing.max_attempts = 2;
    let raw = serde_json::to_vec_pretty(&config).unwrap();
    baton::storage::save_config_atomic(&path, &raw).expect("save");
    assert!(path.with_extension("json.bak").exists());
}
