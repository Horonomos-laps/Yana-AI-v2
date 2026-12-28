//! Anthropic Messages API. Its own format: the key in `x-api-key`, the system prompt beside the
//! messages, and usage split over two events.

mod request;

use super::answer::{count, text, Answer, Finish};
use super::failure::event_failure;
use super::http::{secret, Connection, Reach};
use super::stream::{read_events, Flow};
use crate::model::provider::{ChatMessage, ChatProvider, ChatUsage};
use crate::model::tool::{StreamOutcome, ToolSpec};
use anyhow::{Context, Result};
use request::{build_request_body, prompt_cache_enabled};
use serde_json::Value;
use ureq::http::HeaderValue;

const NAME: &str = "anthropic";
const URL: &str = "https://api.anthropic.com/v1/messages";
const VERSION: &str = "2023-06-01";
const DEFAULT_MODEL: &str = "claude-sonnet-5";

#[derive(Debug)]
pub struct AnthropicProvider {
    connection: Connection,
}

impl Default for AnthropicProvider {
    fn default() -> Self {
        Self {
            connection: Connection::new(URL, Reach::BuiltIn),
        }
    }
}

impl ChatProvider for AnthropicProvider {
    fn name(&self) -> &str {
        NAME
    }
    fn default_model(&self) -> &str {
        DEFAULT_MODEL
    }
    fn requires_key(&self) -> bool {
        true
    }
    fn env_var(&self) -> &str {
        "ANTHROPIC_API_KEY"
    }
    fn supports_vision(&self) -> bool {
        true
    }

    fn stream_chat(
        &self,
        api_key: Option<&str>,
        model: &str,
        system: Option<&str>,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<(ChatUsage, StreamOutcome)> {
        let key = api_key.filter(|key| !key.trim().is_empty()).context(
            "ANTHROPIC_API_KEY not set. Export it, or use --provider ollama for a local model",
        )?;
        let headers = [
            ("x-api-key", secret(key)?),
            ("anthropic-version", HeaderValue::from_static(VERSION)),
        ];
        let body = build_request_body(model, system, messages, tools, prompt_cache_enabled());
        let response = self.connection.post(NAME, &headers, &body)?;
        let mut answer = Answer::new(NAME, !tools.is_empty());
        let mut stop = None;
        let mut complete = false;
        read_events(NAME, response.into_body().into_reader(), |event| {
            match text(event, "/type") {
                "message_stop" => {
                    complete = true;
                    return Ok(Flow::Done);
                }
                "message_delta" => stop = finish(event).or(stop),
                _ => {}
            }
            take_event(&mut answer, event, on_chunk)?;
            Ok(Flow::More)
        })?;
        // The reason comes before the end; without the end the answer was cut off.
        answer.finish = stop.filter(|_| complete);
        answer.conclude()
    }
}

fn take_event(
    answer: &mut Answer<'_>,
    event: &Value,
    on_chunk: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<()> {
    let index = event.get("index");
    match text(event, "/type") {
        "content_block_start" if text(event, "/content_block/type") == "tool_use" => {
            let id = text(event, "/content_block/id");
            let name = text(event, "/content_block/name");
            answer.tool_piece(index, (id, name), "")?;
        }
        "content_block_delta" => {
            if let Some(part) = event.pointer("/delta/text").and_then(Value::as_str) {
                on_chunk(part)?;
            }
            if let Some(part) = event.pointer("/delta/partial_json").and_then(Value::as_str) {
                answer.tool_piece(index, ("", ""), part)?;
            }
        }
        "message_start" => {
            if let Some(usage) = event.pointer("/message/usage") {
                answer.usage.merge(usage_from_message_start(usage));
            }
        }
        "message_delta" => {
            if let Some(usage) = event.get("usage") {
                answer.usage.merge(ChatUsage {
                    output_tokens: count(usage, "output_tokens"),
                    ..ChatUsage::default()
                });
            }
        }
        "error" => return Err(event_failure(NAME, error_status(event), event)),
        _ => {}
    }
    Ok(())
}

fn finish(event: &Value) -> Option<Finish> {
    match event.pointer("/delta/stop_reason")?.as_str()? {
        "tool_use" => Some(Finish::ToolCalls),
        "max_tokens" | "model_context_window_exceeded" => Some(Finish::Length),
        "refusal" => Some(Finish::Filtered),
        _ => Some(Finish::Normal),
    }
}

/// The status Anthropic documents for each error type.
fn error_status(event: &Value) -> u16 {
    match text(event, "/error/type") {
        "invalid_request_error" => 400,
        "authentication_error" => 401,
        "billing_error" => 402,
        "permission_error" => 403,
        "not_found_error" => 404,
        "request_too_large" => 413,
        "rate_limit_error" => 429,
        "api_error" => 500,
        "timeout_error" => 504,
        "overloaded_error" => 529,
        _ => 200,
    }
}

/// `output_tokens` is a placeholder here; the real count comes with `message_delta`.
fn usage_from_message_start(usage: &Value) -> ChatUsage {
    ChatUsage {
        input_tokens: count(usage, "input_tokens"),
        output_tokens: 0,
        cache_read_tokens: count(usage, "cache_read_input_tokens"),
        cache_write_tokens: count(usage, "cache_creation_input_tokens"),
    }
}

#[cfg(test)]
mod tests;
