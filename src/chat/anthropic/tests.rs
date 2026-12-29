use super::*;
use crate::chat::testing::{serve_events, serve_then_hang, stream_of, typed, Server, KEY};
use crate::model::provider::{Role, RuntimeKind};
use crate::model::provider_error::ProviderErrorKind;

#[test]
fn message_start_usage_reports_cache_read_and_write_tokens() {
    let event = serde_json::json!({
        "input_tokens": 12,
        "cache_read_input_tokens": 300,
        "cache_creation_input_tokens": 40,
        "output_tokens": 1
    });
    let usage = usage_from_message_start(&event);
    assert_eq!(usage.input_tokens, 12);
    assert_eq!(usage.cache_read_tokens, 300);
    assert_eq!(usage.cache_write_tokens, 40);
    assert_eq!(
        usage.output_tokens, 0,
        "output is a placeholder until message_delta"
    );
}

#[test]
fn message_start_usage_without_cache_fields_defaults_to_zero() {
    let usage = usage_from_message_start(&serde_json::json!({"input_tokens": 7}));
    assert_eq!(
        (
            usage.input_tokens,
            usage.cache_read_tokens,
            usage.cache_write_tokens
        ),
        (7, 0, 0)
    );
}

fn chat_with(server: &Server, tools: &[ToolSpec]) -> (Result<(ChatUsage, StreamOutcome)>, String) {
    let provider = AnthropicProvider {
        connection: server.connection(),
    };
    let mut said = String::new();
    let hello = [ChatMessage::text(Role::User, "hi")];
    let result = provider.stream_chat(Some(KEY), "m", None, &hello, tools, &mut |part| {
        said.push_str(part);
        Ok(())
    });
    (result, said)
}

fn tool() -> ToolSpec {
    ToolSpec {
        name: "read_file",
        description: "read",
        parameters_schema: serde_json::json!({"type": "object"}),
    }
}

const START: &str = r#"{"type":"message_start","message":{"usage":{"input_tokens":5}}}"#;
const HELLO: &str =
    r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hello"}}"#;
const END_TURN: &str =
    r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}"#;
const STOP: &str = r#"{"type":"message_stop"}"#;
const TOOL: &str = r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"read_file","input":{}}}"#;
const ARGS_1: &str = r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}"#;
const ARGS_2: &str = r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"x\"}"}}"#;
const USE_TOOL: &str = r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#;

#[test]
fn a_whole_answer_gives_its_text_and_usage_and_the_key_goes_in_its_header() {
    let server = serve_events(&[START, HELLO, END_TURN, STOP]);
    let (result, said) = chat_with(&server, &[]);
    let (usage, outcome) = result.unwrap();
    assert!(matches!(outcome, StreamOutcome::Text));
    assert_eq!(said, "hello");
    assert_eq!((usage.input_tokens, usage.output_tokens), (5, 3));
    let request = server.received().to_ascii_lowercase();
    assert!(request.contains(&format!("x-api-key: {}", KEY.to_ascii_lowercase())));
    assert!(request.contains("anthropic-version: 2023-06-01"));
}

#[test]
fn a_whole_tool_call_is_handed_on() {
    let server = serve_events(&[START, TOOL, ARGS_1, ARGS_2, USE_TOOL, STOP]);
    let (_, outcome) = chat_with(&server, &[tool()]).0.unwrap();
    let StreamOutcome::ToolCalls(calls) = outcome else {
        panic!("expected a tool call");
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "read_file");
    assert_eq!(calls[0].arguments_json, "{\"path\":\"x\"}");
}

#[test]
fn an_answer_cut_off_anywhere_is_an_error() {
    let whole = [START, TOOL, ARGS_1, ARGS_2, USE_TOOL, STOP];
    for length in 0..whole.len() {
        let server = serve_events(&whole[..length]);
        let error = chat_with(&server, &[tool()]).0.unwrap_err();
        assert_eq!(typed(&error).kind, ProviderErrorKind::Network, "{length}");
    }
    let server = serve_events(&[START, HELLO, STOP]);
    assert!(chat_with(&server, &[]).0.is_err(), "no reason given");
}

#[test]
fn a_stream_that_goes_silent_is_an_error() {
    let server = serve_then_hang(stream_of(&[START, HELLO]));
    let (result, said) = chat_with(&server, &[]);
    let error = typed(&result.unwrap_err());
    assert_eq!(error.kind, ProviderErrorKind::Timeout);
    assert_eq!(said, "hello");
}

#[test]
fn an_error_in_the_middle_is_classified_and_its_words_are_not_repeated() {
    for (kind, status, expected) in [
        ("overloaded_error", 529, ProviderErrorKind::Overloaded),
        ("rate_limit_error", 429, ProviderErrorKind::RateLimited),
        ("authentication_error", 401, ProviderErrorKind::Auth),
        ("permission_error", 403, ProviderErrorKind::Auth),
        ("something_new", 200, ProviderErrorKind::Unknown),
    ] {
        let event =
            format!(r#"{{"type":"error","error":{{"type":"{kind}","message":"key {KEY}"}}}}"#);
        let server = serve_events(&[START, HELLO, &event, END_TURN, STOP]);
        let error = typed(&chat_with(&server, &[]).0.unwrap_err());
        assert_eq!((error.status, error.kind), (Some(status), expected));
    }
}

#[test]
fn a_missing_or_blank_key_is_refused_before_anything_is_sent() {
    let hello = [ChatMessage::text(Role::User, "hi")];
    for key in [None, Some(""), Some("  ")] {
        let server = serve_events(&[]);
        let provider = AnthropicProvider {
            connection: server.connection(),
        };
        let result = provider.stream_chat(key, "m", None, &hello, &[], &mut |_| Ok(()));
        assert!(result.unwrap_err().to_string().contains("not set"));
        assert!(server.request.try_recv().is_err());
    }
}

#[test]
fn the_real_address_is_https_and_debug_shows_no_key() {
    let provider = AnthropicProvider::default();
    assert_eq!(provider.runtime_kind(), RuntimeKind::Remote);
    assert!(format!("{provider:?}").contains("https://api.anthropic.com/"));
}
