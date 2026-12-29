use super::endpoints::ENDPOINTS;
use super::*;
use crate::chat::testing::{
    assert_no_key, serve_events, serve_raw, serve_status, serve_then_hang, stream_of, typed,
    Server, KEY,
};
use crate::model::catalog::PROVIDERS;
use crate::model::provider::Role;
use crate::model::provider_error::ProviderErrorKind;
use std::time::Duration;

/// `custom`, as a person would enter it, but with limits a test can wait for.
fn local(server: &Server, keyless: bool) -> OpenAiCompatProvider {
    OpenAiCompatProvider {
        connection: server.connection(),
        ..custom(&server.url, "m", keyless).unwrap()
    }
}

fn chat_with(server: &Server, tools: &[ToolSpec]) -> (Result<(ChatUsage, StreamOutcome)>, String) {
    let mut said = String::new();
    let hello = [ChatMessage::text(Role::User, "hi")];
    let provider = local(server, false);
    let result = provider.stream_chat(Some(KEY), "m", None, &hello, tools, &mut |part| {
        said.push_str(part);
        Ok(())
    });
    (result, said)
}

fn tool() -> [ToolSpec; 1] {
    [ToolSpec {
        name: "read_file",
        description: "read",
        parameters_schema: serde_json::json!({"type": "object"}),
    }]
}

const HELLO: &str = r#"{"choices":[{"delta":{"content":"hello"},"finish_reason":null}]}"#;
const STOP: &str = r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#;
const USAGE: &str = r#"{"choices":[],"usage":{"prompt_tokens":7,"completion_tokens":2}}"#;
const DONE: &str = "[DONE]";
const CALL_1: &str = r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":"{\"path\":"}}]}}]}"#;
const CALL_2: &str =
    r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"x\"}"}}]}}]}"#;
const CALLED: &str = r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#;

#[test]
fn a_whole_answer_gives_its_text_and_usage() {
    let server = serve_events(&[HELLO, STOP, USAGE, DONE]);
    let (result, said) = chat_with(&server, &[]);
    let (usage, outcome) = result.unwrap();
    assert!(matches!(outcome, StreamOutcome::Text));
    assert_eq!((usage.input_tokens, usage.output_tokens), (7, 2));
    assert_eq!(said, "hello");
    assert!(server.received().contains(&format!("Bearer {KEY}")));
}

#[test]
fn a_server_that_leaves_out_the_reason_or_the_done_line_is_understood() {
    for events in [[HELLO, STOP], [HELLO, DONE]] {
        let (result, said) = chat_with(&serve_events(&events), &[]);
        assert!(matches!(result.unwrap().1, StreamOutcome::Text));
        assert_eq!(said, "hello");
    }
}

#[test]
fn an_answer_cut_off_in_the_middle_is_an_error() {
    let cut: [&[&str]; 5] = [
        &[],
        &[HELLO],
        &[DONE],
        &[CALL_1, CALL_2],
        &[CALL_1, CALL_2, DONE],
    ];
    for events in cut {
        let error = chat_with(&serve_events(events), &tool()).0.unwrap_err();
        let kind = typed(&error).kind;
        assert_eq!(kind, ProviderErrorKind::Network, "{events:?}");
    }
    let half = chat_with(&serve_events(&[CALL_1, CALLED, DONE]), &tool());
    assert!(half.0.unwrap_err().to_string().contains("incomplete"));
}

#[test]
fn a_response_shorter_than_it_said_is_an_error() {
    let events = format!("data: {HELLO}\n\n");
    let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: 9999\r\n\r\n{events}");
    let error = chat_with(&serve_raw(answer), &[]).0.unwrap_err();
    assert_eq!(typed(&error).kind, ProviderErrorKind::Network);
}

#[test]
fn a_stream_that_goes_silent_is_an_error() {
    let server = serve_then_hang(stream_of(&[HELLO]));
    let error = typed(&chat_with(&server, &[]).0.unwrap_err());
    assert_eq!(error.kind, ProviderErrorKind::Timeout);
}

#[test]
fn a_whole_tool_call_is_handed_on_also_when_the_reason_is_stop() {
    for reason in [CALLED, STOP] {
        let server = serve_events(&[CALL_1, CALL_2, reason, DONE]);
        let StreamOutcome::ToolCalls(calls) = chat_with(&server, &tool()).0.unwrap().1 else {
            panic!("expected a tool call");
        };
        assert_eq!((calls.len(), calls[0].id.as_str()), (1, "c1"));
        assert_eq!(calls[0].arguments_json, "{\"path\":\"x\"}");
    }
}

#[test]
fn an_error_in_the_middle_is_not_a_complete_answer() {
    for (event, kind) in [
        (
            r#"{"error":{"code":429,"message":"KEY"}}"#,
            ProviderErrorKind::RateLimited,
        ),
        (
            r#"{"error":{"code":401,"message":"KEY"}}"#,
            ProviderErrorKind::Auth,
        ),
        (r#"{"error":"KEY"}"#, ProviderErrorKind::Unknown),
        (
            r#"{"choices":[{"finish_reason":"error"}]}"#,
            ProviderErrorKind::Unknown,
        ),
    ] {
        let event = event.replace("KEY", KEY);
        let server = serve_events(&[HELLO, &event, STOP, DONE]);
        assert_eq!(typed(&chat_with(&server, &[]).0.unwrap_err()).kind, kind);
    }
}

#[test]
fn stream_chat_429_is_typed_with_retry_after() {
    let server = serve_status("429 Too Many Requests", "retry-after: 7\r\n", KEY);
    let error = typed(&chat_with(&server, &[]).0.unwrap_err());
    assert_eq!(error.kind, ProviderErrorKind::RateLimited);
    assert_eq!(error.status, Some(429));
    assert_eq!(error.retry_after(), Some(Duration::from_secs(7)));
}

#[test]
fn stream_chat_context_overflow_and_auth_are_typed() {
    let body = r#"{"error":{"code":"context_length_exceeded"}}"#;
    let server = serve_status("400 Bad Request", "", body);
    let error = typed(&chat_with(&server, &[]).0.unwrap_err());
    assert_eq!(error.kind, ProviderErrorKind::ContextOverflow);
    for (line, status) in [("401 Unauthorized", 401), ("403 Forbidden", 403)] {
        let server = serve_status(line, "", r#"{"error":"bad key"}"#);
        let error = typed(&chat_with(&server, &[]).0.unwrap_err());
        assert_eq!(error.kind, ProviderErrorKind::Auth);
        assert_eq!(error.status, Some(status));
    }
}

#[test]
fn an_unreachable_local_server_is_typed_and_says_what_to_check() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    drop(listener);
    let hello = [ChatMessage::text(Role::User, "hi")];
    let provider = custom(&url, "m", true).unwrap();
    let result = provider.stream_chat(None, "m", None, &hello, &[], &mut |_| Ok(()));
    let error = result.unwrap_err();
    assert!(error.to_string().contains("server running?"), "{error}");
    assert_eq!(typed(&error).kind, ProviderErrorKind::Network);
}

#[test]
fn a_key_is_required_where_the_catalog_says_so_and_sent_nowhere_else() {
    let hello = [ChatMessage::text(Role::User, "hi")];
    for key in [None, Some(""), Some(" ")] {
        let server = serve_events(&[HELLO, DONE]);
        let result =
            local(&server, false).stream_chat(key, "m", None, &hello, &[], &mut |_| Ok(()));
        assert!(result.is_err());
        assert!(server.request.try_recv().is_err());
    }
    let server = serve_events(&[HELLO, DONE]);
    let keyless = local(&server, true);
    let sent = keyless.stream_chat(Some(KEY), "m", None, &hello, &[], &mut |_| Ok(()));
    sent.unwrap();
    assert!(!server.received().contains(KEY), "a key for something else");
}

#[test]
fn models_are_listed_sorted_and_without_ids_that_do_not_print() {
    let body = r#"{"data":[{"id":"b"},{"id":"a"},{"id":"x\u001b[2J"},{"id":"y\nz"},{"id":""},{}]}"#;
    let server = serve_status("200 OK", "", body);
    let models = local(&server, false).list_models(Some(KEY)).unwrap();
    let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert!(server.received().starts_with("GET /v1/models HTTP/1.1"));
}

#[test]
fn a_failed_or_empty_list_of_models_is_an_error_without_the_providers_words() {
    let server = serve_status("401 Unauthorized", "", KEY);
    let error = local(&server, false).list_models(Some(KEY)).unwrap_err();
    assert_eq!(typed(&error).status, Some(401));
    for body in [r#"{"data":[]}"#, "{}", "not json"] {
        let server = serve_status("200 OK", "", body);
        assert_no_key(&local(&server, false).list_models(Some(KEY)).unwrap_err());
    }
}

#[test]
fn an_entered_address_is_this_machine_or_public_https() {
    for (url, kind) in [
        ("http://127.0.0.1:9/v1/chat/completions", RuntimeKind::Local),
        ("http://localhost:9/v1", RuntimeKind::Local),
        ("http://[::1]:9/v1", RuntimeKind::Local),
        ("https://api.example.com/v1", RuntimeKind::Remote),
    ] {
        let provider = custom(url, "m", false).unwrap();
        assert_eq!(provider.runtime_kind(), kind, "{url}");
    }
    for bad in [
        "http://api.example.com/v1",
        "http://192.168.1.5:8080/v1",
        "http://127.0.0.1.example.com/v1",
        "http://localhost@example.com/v1",
        "https://user:pass@example.com/v1",
        "http://user@127.0.0.1/v1",
        "https://example.com/v1?key=x",
        "https://example.com/v1#x",
        "file:///etc/passwd",
        "example.com",
        "",
    ] {
        assert!(custom(bad, "m", false).is_err(), "{bad}");
    }
}

#[test]
fn every_built_in_address_fits_its_catalog_entry() {
    for endpoint in ENDPOINTS {
        let entry = find_provider(endpoint.id).unwrap();
        assert_eq!(entry.id, endpoint.id);
        let provider = builtin(endpoint.id).unwrap();
        assert_eq!(
            provider.runtime_kind().label(),
            entry.runtime,
            "{}",
            entry.id
        );
        assert_eq!(provider.requires_key(), entry.requires_key);
        let host = endpoint.url.split('/').nth(2).unwrap();
        let on_this_machine = host.starts_with("127.0.0.1:");
        assert_eq!(on_this_machine, entry.runtime == "LOCAL", "{}", entry.id);
        assert_eq!(!on_this_machine, endpoint.url.starts_with("https://"));
        assert!(provider.models_url().ends_with("/models"));
    }
    let others: Vec<_> = PROVIDERS
        .iter()
        .filter(|entry| builtin(entry.id).is_none())
        .map(|entry| entry.id)
        .collect();
    assert_eq!(
        others,
        ["anthropic", "gemini"],
        "they have their own format"
    );
}
