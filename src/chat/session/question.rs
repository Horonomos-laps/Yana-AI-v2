//! Asking a person about one call.

use crate::model::tool::ToolCall;
use crate::runtime::TurnContext;
use serde_json::Value;

/// How far a turn came.
#[derive(Debug)]
pub enum Step {
    Answered(String),
    /// Nothing goes on until `ChatSession::answer` gets it back.
    Question(Box<Question>),
    Cancelled,
}

/// A call that runs only if a person says yes to it. It can be answered once.
#[derive(Debug)]
#[must_use = "the call waits for `ChatSession::answer`"]
pub struct Question {
    pub(super) turn_id: String,
    pub(super) call: ToolCall,
    pub(super) preview: Value,
}

impl Question {
    pub fn tool(&self) -> &str {
        &self.call.name
    }

    /// What `approval_preview` gave. A yes counts only while the call would still do this.
    pub fn preview(&self) -> &Value {
        &self.preview
    }

    /// The preview is NOT the whole change, and the person must be told so before they answer.
    pub fn is_truncated(&self) -> bool {
        self.preview["truncated"] != Value::Bool(false)
    }
}

/// The turn that goes on after the answer.
pub(super) struct Waiting {
    pub context: TurnContext,
    pub call: ToolCall,
    pub rounds: usize,
}
