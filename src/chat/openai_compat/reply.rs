//! The events of a chat completions stream.

use crate::chat::answer::{count, text, Answer, Finish};
use crate::chat::failure::event_failure;
use crate::chat::stream::End;
use crate::model::provider::ChatUsage;
use crate::model::tool::StreamOutcome;
use anyhow::Result;
use serde_json::Value;

pub(super) struct Reply<'a> {
    answer: Answer<'a>,
    said_something: bool,
}

impl<'a> Reply<'a> {
    pub(super) fn new(answer: Answer<'a>) -> Self {
        Self {
            answer,
            said_something: false,
        }
    }

    pub(super) fn take(
        &mut self,
        provider: &str,
        event: &Value,
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let reason = text(event, "/choices/0/finish_reason");
        // The status was a success long ago, so this is the only sign of a failure.
        if event.get("error").is_some_and(|error| !error.is_null()) || reason == "error" {
            return Err(event_failure(provider, error_status(event), event));
        }
        let part = text(event, "/choices/0/delta/content");
        if !part.is_empty() {
            self.said_something = true;
            on_chunk(part)?;
        }
        let calls = event
            .pointer("/choices/0/delta/tool_calls")
            .and_then(Value::as_array);
        for call in calls.into_iter().flatten() {
            let identity = (text(call, "/id"), text(call, "/function/name"));
            let arguments = text(call, "/function/arguments");
            let index = call.get("index").filter(|index| !index.is_null());
            self.answer.tool_piece(index, identity, arguments)?;
        }
        self.answer.finish = finish(reason).or(self.answer.finish);
        if let Some(usage) = event.get("usage") {
            self.answer.usage.merge(ChatUsage {
                input_tokens: count(usage, "prompt_tokens"),
                output_tokens: count(usage, "completion_tokens"),
                ..ChatUsage::default()
            });
        }
        Ok(())
    }

    /// Some servers give no reason and only announce the end. That is enough for a text, not
    /// for a tool call.
    pub(super) fn conclude(mut self, end: End) -> Result<(ChatUsage, StreamOutcome)> {
        let announced = end == End::Announced && self.said_something;
        if announced && self.answer.finish.is_none() && !self.answer.has_calls() {
            self.answer.finish = Some(Finish::Normal);
        }
        self.answer.conclude()
    }
}

fn finish(reason: &str) -> Option<Finish> {
    match reason {
        "" => None,
        "tool_calls" => Some(Finish::ToolCalls),
        "length" | "model_length" => Some(Finish::Length),
        "content_filter" => Some(Finish::Filtered),
        _ => Some(Finish::Normal),
    }
}

/// Some providers put the status they would have answered with into the event.
fn error_status(event: &Value) -> u16 {
    event
        .pointer("/error/code")
        .and_then(Value::as_u64)
        .and_then(|code| u16::try_from(code).ok())
        .filter(|code| (400..600).contains(code))
        .unwrap_or(200)
}
