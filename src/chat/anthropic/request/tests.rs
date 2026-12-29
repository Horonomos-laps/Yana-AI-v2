use super::*;
use crate::model::tool::{ToolCallRecord, ToolResultRecord};

fn spec() -> ToolSpec {
    ToolSpec {
        name: "read_file",
        description: "read",
        parameters_schema: serde_json::json!({"type": "object"}),
    }
}

#[test]
fn cache_off_keeps_the_original_request_shape() {
    let msgs = [ChatMessage::text(Role::User, "hi")];
    let body = build_request_body("m", Some("be brief"), &msgs, &[spec()], false);
    assert_eq!(body["system"], "be brief");
    assert_eq!(body["messages"][0]["content"], "hi");
    assert!(!body.to_string().contains("cache_control"));
}

#[test]
fn cache_on_marks_the_system_prompt_as_a_cache_breakpoint() {
    let msgs = [ChatMessage::text(Role::User, "hi")];
    let body = build_request_body("m", Some("be brief"), &msgs, &[], true);
    assert_eq!(body["system"][0]["type"], "text");
    assert_eq!(body["system"][0]["text"], "be brief");
    assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
}

#[test]
fn cache_on_marks_only_the_newest_message() {
    let msgs = [
        ChatMessage::text(Role::User, "first"),
        ChatMessage::text(Role::Assistant, "answer"),
        ChatMessage::text(Role::User, "second"),
    ];
    let body = build_request_body("m", None, &msgs, &[], true);
    assert_eq!(
        body["messages"][0]["content"], "first",
        "older turns stay plain strings"
    );
    assert_eq!(body["messages"][1]["content"], "answer");
    let last = &body["messages"][2]["content"];
    assert_eq!(last[0]["type"], "text");
    assert_eq!(last[0]["text"], "second");
    assert_eq!(last[0]["cache_control"]["type"], "ephemeral");
}

#[test]
fn cache_on_marks_the_last_block_of_a_tool_result_message() {
    let mut result = ChatMessage::text(Role::User, "");
    result.tool_result = Some(ToolResultRecord {
        call_id: "c1".to_string(),
        output: "out".to_string(),
        is_error: false,
        denied: false,
    });
    let body = build_request_body("m", None, &[result], &[], true);
    let blocks = &body["messages"][0]["content"];
    assert_eq!(blocks[0]["type"], "tool_result");
    assert_eq!(blocks[0]["cache_control"]["type"], "ephemeral");
}

#[test]
fn cache_on_skips_an_empty_text_message() {
    let body = build_request_body("m", None, &[ChatMessage::text(Role::User, "")], &[], true);
    assert_eq!(body["messages"][0]["content"], "");
    assert!(!body.to_string().contains("cache_control"));
}

#[test]
fn cache_on_marks_the_last_block_of_an_image_message() {
    let message = ChatMessage::text(Role::User, "look").with_images(vec![
        crate::model::provider::ImageAttachment {
            mime_type: "image/png".to_string(),
            data: "aGk=".to_string(),
        },
    ]);
    let body = build_request_body("m", None, &[message], &[], true);
    let blocks = &body["messages"][0]["content"];
    assert!(blocks[0].get("cache_control").is_none());
    assert_eq!(blocks[1]["text"], "look");
    assert_eq!(blocks[1]["cache_control"]["type"], "ephemeral");
}

#[test]
fn cache_on_leaves_the_request_valid_without_system_or_messages() {
    let body = build_request_body("m", None, &[], &[], true);
    assert!(body.get("system").is_none());
    assert_eq!(body["messages"], serde_json::json!([]));
}

#[test]
fn plain_text_message_unchanged_shape() {
    let msgs = [ChatMessage::text(Role::User, "hi")];
    let built = build_anthropic_messages(&msgs);
    assert_eq!(built[0]["role"], "user");
    assert_eq!(built[0]["content"], "hi");
}

#[test]
fn image_message_uses_anthropic_content_blocks() {
    let message = ChatMessage::text(Role::User, "describe").with_images(vec![
        crate::model::provider::ImageAttachment {
            mime_type: "image/jpeg".to_string(),
            data: "aGVsbG8=".to_string(),
        },
    ]);
    let built = build_anthropic_messages(&[message]);
    assert_eq!(built[0]["content"][0]["type"], "image");
    assert_eq!(built[0]["content"][0]["source"]["media_type"], "image/jpeg");
    assert_eq!(built[0]["content"][1]["text"], "describe");
}

#[test]
fn tool_call_message_nests_tool_use_block() {
    let mut m = ChatMessage::text(Role::Assistant, "");
    m.tool_call = Some(ToolCallRecord {
        id: "call_1".to_string(),
        name: "read_file".to_string(),
        arguments_json: "{\"path\":\"x\"}".to_string(),
    });
    let built = build_anthropic_messages(std::slice::from_ref(&m));
    assert_eq!(built[0]["role"], "assistant");
    assert_eq!(built[0]["content"][0]["type"], "tool_use");
    assert_eq!(built[0]["content"][0]["id"], "call_1");
    assert_eq!(built[0]["content"][0]["input"]["path"], "x");
}

#[test]
fn tool_result_message_nests_tool_result_block() {
    let mut m = ChatMessage::text(Role::User, "");
    m.tool_result = Some(ToolResultRecord {
        call_id: "call_1".to_string(),
        output: "file contents".to_string(),
        is_error: false,
        denied: false,
    });
    let built = build_anthropic_messages(std::slice::from_ref(&m));
    assert_eq!(built[0]["role"], "user");
    assert_eq!(built[0]["content"][0]["type"], "tool_result");
    assert_eq!(built[0]["content"][0]["tool_use_id"], "call_1");
    assert_eq!(built[0]["content"][0]["content"], "file contents");
}
