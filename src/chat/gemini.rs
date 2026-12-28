//! Google Gemini. Text and images only: this connection offers no tools, and says so.

use super::answer::{count, text, Answer, Finish};
use super::failure::{coded_status, event_failure};
use super::gen_options;
use super::http::{secret, Connection, Reach};
use super::stream::{read_events, Flow};
use crate::model::provider::{ChatMessage, ChatProvider, ChatUsage, ImageAttachment, Role};
use crate::model::tool::{StreamOutcome, ToolSpec};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

const NAME: &str = "gemini";
const BASE: &str = "https://generativelanguage.googleapis.com/v1beta/models";
const DEFAULT_MODEL: &str = "gemini-3.8-flash";
const MAX_TOKENS: u32 = 2048;
const MAX_MODEL_CHARS: usize = 101;

#[derive(Debug)]
pub struct GeminiProvider {
    connection: Connection,
}

impl Default for GeminiProvider {
    fn default() -> Self {
        Self {
            connection: Connection::new(BASE, Reach::BuiltIn),
        }
    }
}

impl ChatProvider for GeminiProvider {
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
        "GEMINI_API_KEY"
    }
    fn supports_tool_calling(&self) -> bool {
        false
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
        let key = api_key
            .filter(|key| !key.trim().is_empty())
            .context("GEMINI_API_KEY not set")?;
        if !tools.is_empty() {
            bail!("the gemini connection does not offer tools yet");
        }
        let model = canonical_model_id(model)?;
        let url = format!(
            "{}/{model}:streamGenerateContent?alt=sse",
            self.connection.url()
        );
        let headers = [("x-goog-api-key", secret(key)?)];
        let body = build_request(system, messages)?;
        let response = self.connection.at(url).post(NAME, &headers, &body)?;
        let mut answer = Answer::new(NAME, false);
        read_events(NAME, response.into_body().into_reader(), |event| {
            take_event(&mut answer, event, on_chunk)?;
            Ok(Flow::More)
        })?;
        answer.conclude()
    }
}

fn take_event(
    answer: &mut Answer<'_>,
    event: &Value,
    on_chunk: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<()> {
    if event.get("error").is_some() {
        return Err(event_failure(NAME, coded_status(event), event));
    }
    let parts = event.pointer("/candidates/0/content/parts");
    for part in parts.and_then(Value::as_array).into_iter().flatten() {
        if let Some(part) = part.get("text").and_then(Value::as_str) {
            on_chunk(part)?;
        }
    }
    answer.finish = match text(event, "/candidates/0/finishReason") {
        // A refused question has no candidate at all, only the reason.
        "" if !text(event, "/promptFeedback/blockReason").is_empty() => Some(Finish::Filtered),
        "" => answer.finish,
        "STOP" => Some(Finish::Normal),
        "MAX_TOKENS" => Some(Finish::Length),
        // SAFETY, RECITATION and the like: the answer was stopped, not finished.
        _ => Some(Finish::Filtered),
    };
    if let Some(usage) = event.get("usageMetadata") {
        answer.usage.merge(ChatUsage {
            input_tokens: count(usage, "promptTokenCount"),
            output_tokens: count(usage, "candidatesTokenCount"),
            ..ChatUsage::default()
        });
    }
    Ok(())
}

/// The model is part of the address, so it may hold nothing that could change the address.
fn canonical_model_id(model: &str) -> Result<&str> {
    let model = model.strip_prefix("models/").unwrap_or(model);
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
    if model.is_empty() || model.len() > MAX_MODEL_CHARS || !model.bytes().all(plain) {
        bail!("invalid Gemini model id");
    }
    Ok(model)
}

fn build_request(system: Option<&str>, messages: &[ChatMessage]) -> Result<Value> {
    let contents: Vec<Value> = messages.iter().map(wire_message).collect::<Result<_>>()?;
    let mut body = json!({
        "contents": contents,
        "generationConfig": { "maxOutputTokens": MAX_TOKENS },
    });
    gen_options::apply_gemini(&mut body["generationConfig"], gen_options::active());
    if let Some(system) = system.filter(|text| !text.is_empty()) {
        body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
    }
    Ok(body)
}

/// A turn with a tool call or its result has nothing this format could carry. Sending it empty
/// would hide from the model what happened.
fn wire_message(message: &ChatMessage) -> Result<Value> {
    if message.tool_call.is_some() || message.tool_result.is_some() {
        bail!("this conversation used tools, which the gemini connection cannot send yet");
    }
    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "model",
    };
    let words = Some(&message.content).filter(|text| !text.is_empty());
    let parts: Vec<Value> = message
        .images
        .iter()
        .map(wire_image)
        .chain(words.map(|text| json!({ "text": text })))
        .collect();
    Ok(json!({ "role": role, "parts": parts }))
}

fn wire_image(image: &ImageAttachment) -> Value {
    json!({ "inlineData": { "mimeType": image.mime_type, "data": image.data } })
}

#[cfg(test)]
mod tests;
