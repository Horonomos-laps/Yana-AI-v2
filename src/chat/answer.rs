//! Whether an answer is complete, and the tool calls in it.
//!
//! A tool call is handed on only when the provider said the answer is finished and the call has
//! a name and whole arguments. Anything less is an error, never a call with a guess in it.

use super::failure::{cut_off, damaged, refused};
use crate::model::provider::ChatUsage;
use crate::model::tool::{StreamOutcome, ToolCall, ToolCallAccumulator};
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const MAX_CALLS: usize = 64;
/// Names, ids and arguments of all calls of one answer together.
const MAX_CALL_BYTES: usize = 2 * 1024 * 1024;

/// Why the provider stopped, in the terms all of them share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Finish {
    Normal,
    ToolCalls,
    /// The limit on the answer's length was reached.
    Length,
    /// The provider's own filter ended the answer.
    Filtered,
}

pub(super) struct Answer<'a> {
    provider: &'a str,
    tools_offered: bool,
    pub(super) usage: ChatUsage,
    pub(super) finish: Option<Finish>,
    /// Id and name per index, to notice two calls that arrive as one.
    seen: BTreeMap<u32, (String, String)>,
    calls: ToolCallAccumulator,
    call_bytes: usize,
}

impl<'a> Answer<'a> {
    pub(super) fn new(provider: &'a str, tools_offered: bool) -> Self {
        Self {
            provider,
            tools_offered,
            usage: ChatUsage::default(),
            finish: None,
            seen: BTreeMap::new(),
            calls: ToolCallAccumulator::new(),
            call_bytes: 0,
        }
    }

    /// One piece of a tool call. Id and name may be empty after the first piece, and may be
    /// repeated, but not changed.
    pub(super) fn tool_piece(
        &mut self,
        index: Option<&Value>,
        (id, name): (&str, &str),
        arguments: &str,
    ) -> Result<()> {
        if !self.tools_offered {
            return Err(refused(
                "the provider called a tool although none was offered",
            ));
        }
        let index = match index {
            None => 0,
            Some(value) => value
                .as_u64()
                .and_then(|index| u32::try_from(index).ok())
                .ok_or_else(|| damaged(self.provider, "a tool call has an invalid index"))?,
        };
        self.call_bytes += id.len() + name.len() + arguments.len();
        let known = self.seen.entry(index).or_default();
        if !(keep(&mut known.0, id) && keep(&mut known.1, name)) {
            return Err(damaged(
                self.provider,
                "two tool calls arrived mixed together",
            ));
        }
        if self.seen.len() > MAX_CALLS || self.call_bytes > MAX_CALL_BYTES {
            return Err(refused("the tool calls are larger than the allowed amount"));
        }
        self.calls.start(index, id.to_string(), name.to_string());
        self.calls.append_args(index, arguments);
        Ok(())
    }

    pub(super) fn has_calls(&self) -> bool {
        !self.seen.is_empty()
    }

    pub(super) fn conclude(self) -> Result<(ChatUsage, StreamOutcome)> {
        let provider = self.provider;
        let has_calls = self.has_calls();
        match self.finish {
            None => return Err(cut_off(provider)),
            Some(Finish::Filtered) => {
                return Err(refused("the provider's filter stopped the answer"));
            }
            Some(Finish::Length) if has_calls => {
                return Err(refused(
                    "the answer reached its length limit inside a tool call",
                ));
            }
            Some(Finish::ToolCalls) if !has_calls => {
                return Err(damaged(
                    provider,
                    "the provider announced a tool call but sent none",
                ));
            }
            Some(Finish::Length) => return Ok((self.usage, StreamOutcome::CutOffText)),
            Some(_) if !has_calls => return Ok((self.usage, StreamOutcome::Text)),
            Some(_) => {}
        }
        let expected = self.seen.len();
        let calls: Vec<ToolCall> = self
            .calls
            .finish()
            .into_iter()
            .map(|call| with_whole_arguments(provider, call))
            .collect::<Result<_>>()?;
        // The accumulator leaves out calls without a name.
        if calls.len() != expected {
            return Err(damaged(provider, "a tool call has no name"));
        }
        Ok((self.usage, StreamOutcome::ToolCalls(calls)))
    }
}

/// Stores a value the first time. False when it differs from the one already there.
fn keep(known: &mut String, value: &str) -> bool {
    if known.is_empty() {
        known.push_str(value);
    }
    value.is_empty() || known == value
}

/// No arguments at all is how a tool without parameters is called.
fn with_whole_arguments(provider: &str, mut call: ToolCall) -> Result<ToolCall> {
    if call.arguments_json.trim().is_empty() {
        call.arguments_json = "{}".to_string();
    }
    match serde_json::from_str::<Map<String, Value>>(&call.arguments_json) {
        Ok(_) => Ok(call),
        Err(_) => Err(damaged(
            provider,
            "a tool call arrived with incomplete arguments",
        )),
    }
}

/// A count in a usage report, zero when it is missing.
pub(super) fn count(usage: &Value, field: &str) -> u64 {
    usage.get(field).and_then(Value::as_u64).unwrap_or(0)
}

/// A text field, empty when it is missing.
pub(super) fn text<'v>(value: &'v Value, pointer: &str) -> &'v str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

#[cfg(test)]
mod tests;
