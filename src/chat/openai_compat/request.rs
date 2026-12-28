//! The chat completions request.

use crate::chat::gen_options;
use crate::model::provider::{ChatMessage, ImageAttachment, Role};
use crate::model::tool::ToolSpec;
use serde_json::{json, Value};

pub(super) fn build(
    model: &str,
    system: Option<&str>,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
) -> Value {
    let system = system.map(|text| json!({ "role": "system", "content": text }));
    let messages: Vec<Value> = system
        .into_iter()
        .chain(messages.iter().map(wire_message))
        .collect();
    let mut body = json!({
        "model": model,
        "stream": true,
        "messages": messages,
        // Without this the stream never says how many tokens were used.
        "stream_options": { "include_usage": true },
    });
    gen_options::apply_openai_compat(&mut body, gen_options::active());
    if !tools.is_empty() {
        body["tools"] = tools.iter().map(wire_tool).collect();
    }
    body
}

fn wire_tool(tool: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters_schema,
        },
    })
}

/// A tool result has its own role here, `tool`, although it is a user turn in a conversation.
fn wire_message(message: &ChatMessage) -> Value {
    if let Some(call) = &message.tool_call {
        return json!({
            "role": "assistant",
            "content": Value::Null,
            "tool_calls": [{
                "id": call.id,
                "type": "function",
                "function": { "name": call.name, "arguments": call.arguments_json },
            }],
        });
    }
    if let Some(result) = &message.tool_result {
        return json!({
            "role": "tool",
            "tool_call_id": result.call_id,
            "content": result.output,
        });
    }
    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    if message.images.is_empty() {
        return json!({ "role": role, "content": message.content });
    }
    let text = json!({ "type": "text", "text": message.content });
    let content: Vec<Value> = message
        .images
        .iter()
        .map(wire_image)
        .chain([text])
        .collect();
    json!({ "role": role, "content": content })
}

fn wire_image(image: &ImageAttachment) -> Value {
    let url = format!("data:{};base64,{}", image.mime_type, image.data);
    json!({ "type": "image_url", "image_url": { "url": url } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tool::{ToolCallRecord, ToolResultRecord};

    #[test]
    fn plain_text_message_unchanged_shape() {
        let built = wire_message(&ChatMessage::text(Role::User, "hi"));
        assert_eq!(built, json!({"role": "user", "content": "hi"}));
    }

    #[test]
    fn image_message_uses_openai_multimodal_content() {
        let image = ImageAttachment {
            mime_type: "image/png".to_string(),
            data: "aGVsbG8=".to_string(),
        };
        let message = ChatMessage::text(Role::User, "describe").with_images(vec![image]);
        let built = wire_message(&message);
        assert_eq!(built["content"][0]["type"], "image_url");
        assert_eq!(
            built["content"][0]["image_url"]["url"],
            "data:image/png;base64,aGVsbG8="
        );
        assert_eq!(built["content"][1]["text"], "describe");
    }

    #[test]
    fn tool_call_message_becomes_assistant_tool_calls_array() {
        let mut message = ChatMessage::text(Role::Assistant, "");
        message.tool_call = Some(ToolCallRecord {
            id: "call_1".to_string(),
            name: "read_file".to_string(),
            arguments_json: "{\"path\":\"x\"}".to_string(),
        });
        let built = wire_message(&message);
        assert_eq!(built["role"], "assistant");
        assert_eq!(built["tool_calls"][0]["id"], "call_1");
        assert_eq!(built["tool_calls"][0]["function"]["name"], "read_file");
    }

    #[test]
    fn tool_result_message_becomes_role_tool() {
        let mut message = ChatMessage::text(Role::User, "");
        message.tool_result = Some(ToolResultRecord {
            call_id: "call_1".to_string(),
            output: "file contents".to_string(),
            is_error: false,
            denied: false,
        });
        let built = wire_message(&message);
        assert_eq!(built["role"], "tool");
        assert_eq!(built["tool_call_id"], "call_1");
        assert_eq!(built["content"], "file contents");
    }

    #[test]
    fn the_system_prompt_comes_first_and_tools_only_when_offered() {
        let hello = [ChatMessage::text(Role::User, "hi")];
        let plain = build("m", Some("be brief"), &hello, &[]);
        assert_eq!(plain["messages"][0]["role"], "system");
        assert_eq!(plain["messages"][1]["content"], "hi");
        assert_eq!(plain["stream_options"]["include_usage"], true);
        assert!(plain.get("tools").is_none());
        let tool = ToolSpec {
            name: "read_file",
            description: "read",
            parameters_schema: json!({"type": "object"}),
        };
        let with_tool = build("m", None, &hello, &[tool]);
        assert_eq!(with_tool["messages"][0]["role"], "user");
        assert_eq!(with_tool["tools"][0]["function"]["name"], "read_file");
    }
}
