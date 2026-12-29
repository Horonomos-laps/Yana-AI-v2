use super::*;
use crate::chat::testing::{serve_events, serve_status, typed, Server, KEY};
use crate::model::provider_error::ProviderErrorKind;
use crate::model::tool::ToolResultRecord;

const HELLO: &str = r#"{"candidates":[{"content":{"parts":[{"text":"hel"},{"text":"lo"}]}}]}"#;
const STOP: &str = r#"{"candidates":[{"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":4,"candidatesTokenCount":2}}"#;

fn chat_with(server: &Server) -> (Result<(ChatUsage, StreamOutcome)>, String) {
    let provider = GeminiProvider {
        connection: server.connection(),
    };
    let mut said = String::new();
    let hello = [ChatMessage::text(Role::User, "hi")];
    let result = provider.stream_chat(Some(KEY), "models/m-1", None, &hello, &[], &mut |part| {
        said.push_str(part);
        Ok(())
    });
    (result, said)
}

#[test]
fn a_whole_answer_gives_its_text_and_usage_and_the_key_is_not_in_the_address() {
    let server = serve_events(&[HELLO, STOP]);
    let (result, said) = chat_with(&server);
    let (usage, outcome) = result.unwrap();
    assert!(matches!(outcome, StreamOutcome::Text));
    assert_eq!((usage.input_tokens, usage.output_tokens), (4, 2));
    assert_eq!(said, "hello");
    let request = server.received();
    let address = request.lines().next().unwrap();
    assert!(address.contains("/m-1:streamGenerateContent?alt=sse"));
    assert!(!address.contains(KEY) && request.contains(KEY));
}

#[test]
fn an_answer_without_its_end_is_an_error() {
    for events in [[].as_slice(), &[HELLO]] {
        let error = typed(&chat_with(&serve_events(events)).0.unwrap_err());
        assert_eq!(error.kind, ProviderErrorKind::Network);
    }
}

#[test]
fn a_blocked_question_or_answer_is_an_error() {
    for event in [
        r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#,
        r#"{"candidates":[{"finishReason":"SAFETY"}]}"#,
        r#"{"candidates":[{"finishReason":"SOMETHING_NEW"}]}"#,
    ] {
        let error = chat_with(&serve_events(&[HELLO, event])).0.unwrap_err();
        assert!(error.to_string().contains("filter"), "{event}: {error}");
    }
}

#[test]
fn failures_keep_their_status() {
    let event = format!(r#"{{"error":{{"code":503,"message":"{KEY}"}}}}"#);
    let error = typed(&chat_with(&serve_events(&[HELLO, &event])).0.unwrap_err());
    assert_eq!(error.kind, ProviderErrorKind::Overloaded);
    let server = serve_status("400 Bad Request", "", "API key not valid");
    let error = typed(&chat_with(&server).0.unwrap_err());
    assert_eq!(
        (error.status, error.kind),
        (Some(400), ProviderErrorKind::Auth)
    );
}

#[test]
fn model_id_is_path_neutral() {
    assert_eq!(
        canonical_model_id("models/gemini-2.0-flash").unwrap(),
        "gemini-2.0-flash"
    );
    for bad in ["../escape", "gemini?key=secret", "", "a/b", "a:b", "a%2f"] {
        assert!(canonical_model_id(bad).is_err(), "{bad}");
    }
}

#[test]
fn multimodal_message_uses_inline_data() {
    let image = ImageAttachment {
        mime_type: "image/webp".to_string(),
        data: "aGVsbG8=".to_string(),
    };
    let message = ChatMessage::text(Role::User, "describe").with_images(vec![image]);
    let built = wire_message(&message).unwrap();
    assert_eq!(built["role"], "user");
    assert_eq!(built["parts"][0]["inlineData"]["mimeType"], "image/webp");
    assert_eq!(built["parts"][1]["text"], "describe");
}

#[test]
fn tools_and_turns_with_tools_are_refused_not_dropped() {
    let mut turn = ChatMessage::text(Role::User, "");
    turn.tool_result = Some(ToolResultRecord {
        call_id: "c".to_string(),
        output: "text".to_string(),
        is_error: false,
        denied: false,
    });
    assert!(build_request(None, &[turn]).is_err());
    let tool = ToolSpec {
        name: "read_file",
        description: "read",
        parameters_schema: json!({}),
    };
    let hello = [ChatMessage::text(Role::User, "hi")];
    let provider = GeminiProvider::default();
    let result = provider.stream_chat(Some(KEY), "m", None, &hello, &[tool], &mut |_| Ok(()));
    assert!(result.unwrap_err().to_string().contains("tools"));
}
