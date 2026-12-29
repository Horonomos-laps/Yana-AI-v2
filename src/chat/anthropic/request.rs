//! The Messages API request.

use crate::model::provider::{ChatMessage, Role};
use crate::model::tool::ToolSpec;

/// So that one reply cannot grow the conversation without bound. Settings may ask for another.
const MAX_TOKENS: u32 = 4096;

/// Operator kill switch for prompt caching (WS1 P4). On by default. Set
/// `YANA_PROMPT_CACHE` to `0`, `off` or `false` to send plain requests, for
/// example if cache-write pricing surprises a bill. Read per request; tests
/// call `build_request_body` directly and never touch the environment.
pub(super) fn prompt_cache_enabled() -> bool {
    !matches!(
        std::env::var("YANA_PROMPT_CACHE").as_deref().map(str::trim),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// Assemble the Messages API request body. With `cache` set, the system prompt
/// and the newest message carry an ephemeral `cache_control` breakpoint so
/// the stable prefix (tools, system, earlier turns) is billed at the cache
/// read rate on the next turn. Prefixes under the model's minimum cacheable
/// size are simply not cached by the API, which is harmless.
pub(super) fn build_request_body(
    model: &str,
    system: Option<&str>,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
    cache: bool,
) -> serde_json::Value {
    let mut built_messages = build_anthropic_messages(messages);
    if cache {
        mark_last_message_cacheable(&mut built_messages);
    }
    let mut body = serde_json::json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "stream": true,
        "messages": built_messages,
    });
    crate::chat::gen_options::apply_anthropic(&mut body, crate::chat::gen_options::active());
    if let Some(sys) = system {
        body["system"] = if cache {
            serde_json::json!([{"type": "text", "text": sys, "cache_control": cache_marker()}])
        } else {
            serde_json::Value::String(sys.to_string())
        };
    }
    if !tools.is_empty() {
        body["tools"] = serde_json::Value::Array(
            tools
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters_schema,
                    })
                })
                .collect(),
        );
    }
    body
}

fn cache_marker() -> serde_json::Value {
    serde_json::json!({"type": "ephemeral"})
}

/// Put a cache breakpoint on the last content block of the newest message. A
/// plain-string message becomes a one-block array first, because the API
/// only accepts `cache_control` on a block. Empty text is skipped: the API
/// rejects `cache_control` on an empty text block.
fn mark_last_message_cacheable(messages: &mut [serde_json::Value]) {
    let Some(last) = messages.last_mut() else {
        return;
    };
    let content = &mut last["content"];
    if let Some(text) = content.as_str().map(str::to_string) {
        if text.is_empty() {
            return;
        }
        *content = serde_json::json!([{"type": "text", "text": text}]);
    }
    if let Some(block) = content.as_array_mut().and_then(|blocks| blocks.last_mut()) {
        block["cache_control"] = cache_marker();
    }
}

/// Anthropic's own wire shape for tool-call/tool-result turns: a `tool_use`
/// block nests inside an assistant-role message; a `tool_result` block
/// nests inside a user-role message addressed back. `ChatMessage.role` is
/// already set correctly for both cases by whoever constructed it (see
/// `history.rs`'s module doc) — this function only decides the `content`
/// shape, never the `role`.
fn build_anthropic_messages(messages: &[ChatMessage]) -> Vec<serde_json::Value> {
    messages
        .iter()
        .map(|m| {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            if let Some(tc) = &m.tool_call {
                let input: serde_json::Value =
                    serde_json::from_str(&tc.arguments_json).unwrap_or(serde_json::json!({}));
                serde_json::json!({
                    "role": role,
                    "content": [{"type": "tool_use", "id": tc.id, "name": tc.name, "input": input}],
                })
            } else if let Some(tr) = &m.tool_result {
                serde_json::json!({
                    "role": role,
                    "content": [{
                        "type": "tool_result",
                        "tool_use_id": tr.call_id,
                        "content": tr.output,
                        "is_error": tr.is_error,
                    }],
                })
            } else {
                if m.images.is_empty() {
                    serde_json::json!({ "role": role, "content": m.content })
                } else {
                    let mut content = m
                        .images
                        .iter()
                        .map(|image| {
                            serde_json::json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": image.mime_type,
                                    "data": image.data,
                                }
                            })
                        })
                        .collect::<Vec<_>>();
                    content.push(serde_json::json!({ "type": "text", "text": m.content }));
                    serde_json::json!({ "role": role, "content": content })
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
