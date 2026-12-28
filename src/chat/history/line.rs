//! One line of a conversation file.

use super::{now, SCHEMA_VERSION};
use crate::model::provider::{ChatMessage, Role};
use crate::model::tool::{ToolCallRecord, ToolResultRecord};
use serde::{Deserialize, Serialize};

/// A tool call is an assistant's line and a tool result a user's line, both with empty
/// `content`. There is no other role: a line that claims to be the system's cannot be read, so
/// an edited file cannot give itself the system's authority. Images are not kept.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct HistoryLine {
    pub schema_version: String,
    pub session_id: String,
    pub id: String,
    pub ts: String,
    pub role: Role,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<ToolCallRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_result: Option<ToolResultRecord>,
}

impl HistoryLine {
    pub fn new(session: &str, role: Role, content: &str) -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            session_id: session.to_string(),
            id: uuid::Uuid::new_v4().to_string(),
            ts: now(),
            role,
            content: content.to_string(),
            provider: None,
            model: None,
            input_tokens: None,
            output_tokens: None,
            duration_ms: None,
            truncated: false,
            error: None,
            tool_call: None,
            tool_result: None,
        }
    }

    pub fn call(session: &str, call: &ToolCallRecord) -> Self {
        Self {
            tool_call: Some(call.clone()),
            ..Self::new(session, Role::Assistant, "")
        }
    }

    pub fn result(session: &str, result: &ToolResultRecord) -> Self {
        Self {
            tool_result: Some(result.clone()),
            ..Self::new(session, Role::User, "")
        }
    }

    pub fn of(session: &str, message: &ChatMessage) -> Self {
        Self {
            tool_call: message.tool_call.clone(),
            tool_result: message.tool_result.clone(),
            ..Self::new(session, message.role, &message.content)
        }
    }

    pub fn said_by(self, provider: &str, model: &str) -> Self {
        Self {
            provider: Some(provider.to_string()),
            model: Some(model.to_string()),
            ..self
        }
    }

    /// `None` for text that is not a line of a conversation.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let line: Self = serde_json::from_slice(bytes).ok()?;
        let fits = match (&line.tool_call, &line.tool_result) {
            (Some(_), None) => line.role == Role::Assistant,
            (None, Some(_)) => line.role == Role::User,
            (None, None) => true,
            (Some(_), Some(_)) => false,
        };
        fits.then_some(line)
    }

    /// `None` for a line that says nothing, such as the note of an error.
    pub fn into_message(self) -> Option<ChatMessage> {
        let empty =
            self.content.is_empty() && self.tool_call.is_none() && self.tool_result.is_none();
        (!empty).then(|| ChatMessage {
            tool_call: self.tool_call,
            tool_result: self.tool_result,
            ..ChatMessage::text(self.role, self.content)
        })
    }
}

/// The lines of a file, numbered from 1, without empty ones.
pub(super) fn split(bytes: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let lines = bytes.split(|byte| *byte == b'\n').enumerate();
    lines
        .map(|(index, line)| (index + 1, line.trim_ascii()))
        .filter(|(_, line)| !line.is_empty())
}
