//! What was said and done, in memory and on disk, taken from the events of the turn. So it is
//! complete up to the moment at which a turn fails, is stopped, or the program ends.

use super::Setup;
use crate::chat::history::{derive_title, AssistantTurn, History, SessionMetadata};
use crate::model::provider::{ChatMessage, ChatUsage, Role};
use crate::model::tool::{ToolCallRecord, ToolResultRecord};
use crate::runtime::RuntimeEvent;
use anyhow::Result;
use std::time::Instant;

pub(super) struct Record {
    /// `None` when the conversation is not kept.
    history: Option<History>,
    details: SessionMetadata,
    messages: Vec<ChatMessage>,
    /// The answer that is arriving.
    reply: String,
    usage: ChatUsage,
    started: Instant,
    /// A call that has no result yet.
    open_call: Option<String>,
}

impl Record {
    pub fn new(
        history: Option<History>,
        details: SessionMetadata,
        messages: Vec<ChatMessage>,
    ) -> Self {
        Self {
            history,
            details,
            messages,
            reply: String::new(),
            usage: ChatUsage::default(),
            started: Instant::now(),
            open_call: None,
        }
    }

    pub fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }

    /// An error means that nothing was added.
    pub fn user(&mut self, text: &str) -> Result<()> {
        if self.messages.is_empty() {
            self.details.title = derive_title(text);
        }
        if let Some(history) = &self.history {
            history.append_user(&self.details.session_id, text)?;
            history.save_metadata(&mut self.details)?;
        }
        self.messages.push(ChatMessage::text(Role::User, text));
        Ok(())
    }

    /// Gives a message when something could not be saved. It is still in memory then, and the
    /// signed receipts do not depend on this file.
    pub fn take(&mut self, event: &RuntimeEvent) -> Option<String> {
        let saved = match event {
            RuntimeEvent::MessageStarted => {
                self.reply.clear();
                self.usage = ChatUsage::default();
                self.started = Instant::now();
                Ok(())
            }
            RuntimeEvent::TextDelta(text) => {
                self.reply.push_str(text);
                Ok(())
            }
            RuntimeEvent::Metrics(usage) => {
                self.usage = *usage;
                Ok(())
            }
            RuntimeEvent::MessageCompleted(_) => self.assistant(false, None),
            // After a whole answer nothing is left in `reply`, and nothing is added twice.
            RuntimeEvent::Cancelled { .. } => self.assistant(true, None),
            RuntimeEvent::Error { message } => self.assistant(true, Some(message)),
            RuntimeEvent::ToolRequested(call) => self.call(call.clone().into()),
            RuntimeEvent::ToolCompleted(result) => self.result(result.clone()),
            _ => Ok(()),
        };
        saved
            .err()
            .map(|error| format!("the conversation could not be saved: {error:#}"))
    }

    /// Gives a call that is still open a result. One that cannot be saved is filled in when the
    /// conversation is loaded.
    pub fn close(&mut self, output: &str) {
        if let Some(call_id) = self.open_call.take() {
            let _ = self.result(ToolResultRecord {
                call_id,
                output: output.to_string(),
                is_error: true,
                denied: false,
            });
        }
    }

    fn assistant(&mut self, truncated: bool, error: Option<&str>) -> Result<()> {
        let content = std::mem::take(&mut self.reply);
        if content.is_empty() && error.is_none() {
            return Ok(());
        }
        let turn = AssistantTurn {
            provider: &self.details.provider,
            model: &self.details.model,
            content: &content,
            input_tokens: self.usage.input_tokens,
            output_tokens: self.usage.output_tokens,
            duration_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            truncated,
            error,
        };
        let saved = self.save(|history, session| history.append_assistant(session, &turn));
        if !content.is_empty() {
            self.messages
                .push(ChatMessage::text(Role::Assistant, content));
        }
        saved
    }

    fn call(&mut self, call: ToolCallRecord) -> Result<()> {
        let (provider, model) = (&self.details.provider, &self.details.model);
        let saved =
            self.save(|history, session| history.append_tool_call(session, provider, model, &call));
        self.open_call = Some(call.id.clone());
        self.messages.push(ChatMessage {
            tool_call: Some(call),
            ..ChatMessage::text(Role::Assistant, "")
        });
        saved
    }

    fn result(&mut self, result: ToolResultRecord) -> Result<()> {
        self.open_call = None;
        let saved = self.save(|history, session| history.append_tool_result(session, &result));
        self.messages.push(ChatMessage {
            tool_result: Some(result),
            ..ChatMessage::text(Role::User, "")
        });
        saved
    }

    fn save(&self, write: impl FnOnce(&History, &str) -> Result<()>) -> Result<()> {
        match &self.history {
            Some(history) => write(history, &self.details.session_id),
            None => Ok(()),
        }
    }
}

pub(super) fn details(setup: &Setup, earlier: &[ChatMessage]) -> SessionMetadata {
    let mut details =
        SessionMetadata::new(&setup.session_id, setup.provider.name(), &setup.model, None);
    if earlier.is_empty() {
        return details;
    }
    // Of the saved details only these two are used: the file can come with a cloned project.
    match History::new(&setup.root).load_metadata(&setup.session_id) {
        Ok(saved) => {
            details.title = saved.title;
            details.created_at = saved.created_at;
        }
        Err(_) => {
            let first = earlier.iter().find(|m| m.role == Role::User);
            details.title = derive_title(first.map_or("", |m| m.content.as_str()));
        }
    }
    details
}
