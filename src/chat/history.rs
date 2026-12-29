//! Conversations of a project, kept in `.yana-ai/chat-history/` in the original's format.
//!
//! `<session>.jsonl` has one line for each message and only grows. `<session>.meta.json` holds
//! the title and the choices made for the session, and `workspace.json` which sessions are open.
//! Conversations can contain secrets: `store` keeps the files private and within limits.
//!
//! The original could also copy each line to a session database. That needs a library which is
//! not in this version.

mod line;
mod load;
mod metadata;
mod summary;

pub use load::Loaded;
pub use metadata::{GenerationSettings, SessionMetadata, WorkspaceState};
pub use summary::{derive_title, SessionSummary};

use super::store::{is_plain_id, Folder};
use crate::model::provider::{ChatMessage, Role};
use crate::model::tool::{ToolCallRecord, ToolResultRecord};
use anyhow::{ensure, Result};
use line::HistoryLine;
use std::path::{Path, PathBuf};

const FOLDER: [&str; 2] = [".yana-ai", "chat-history"];
const EXPORTS: [&str; 2] = [".yana-ai", "exports"];
const SCHEMA_VERSION: &str = "1.0";
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_SESSION_BYTES: u64 = 64 * 1024 * 1024;

/// The conversations of the project at `root`.
#[derive(Debug, Clone)]
pub struct History {
    root: PathBuf,
}

/// An answer, whole or in part, and what it took.
#[derive(Debug, Clone, Default)]
pub struct AssistantTurn<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub content: &'a str,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub duration_ms: u64,
    pub truncated: bool,
    pub error: Option<&'a str>,
}

impl History {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub fn append_user(&self, session: &str, content: &str) -> Result<()> {
        self.append(session, &HistoryLine::new(session, Role::User, content))
    }

    pub fn append_assistant(&self, session: &str, turn: &AssistantTurn<'_>) -> Result<()> {
        let line = HistoryLine {
            input_tokens: Some(turn.input_tokens),
            output_tokens: Some(turn.output_tokens),
            duration_ms: Some(turn.duration_ms),
            truncated: turn.truncated,
            error: turn.error.map(str::to_string),
            ..HistoryLine::new(session, Role::Assistant, turn.content)
                .said_by(turn.provider, turn.model)
        };
        self.append(session, &line)
    }

    /// To be called when the model proposes the call, before anyone is asked about it.
    pub fn append_tool_call(
        &self,
        session: &str,
        provider: &str,
        model: &str,
        call: &ToolCallRecord,
    ) -> Result<()> {
        let line = HistoryLine::call(session, call).said_by(provider, model);
        self.append(session, &line)
    }

    pub fn append_tool_result(&self, session: &str, result: &ToolResultRecord) -> Result<()> {
        self.append(session, &HistoryLine::result(session, result))
    }

    fn append(&self, session: &str, line: &HistoryLine) -> Result<()> {
        let name = messages_file(session)?;
        let bytes = line_bytes(line)?;
        Folder::create(&self.root, &FOLDER)?.append_line(&name, &bytes, MAX_SESSION_BYTES)
    }

    /// Replaces the messages of a session, all at once. What each answer took is not known here
    /// and is left out.
    pub fn rewrite(
        &self,
        session: &str,
        provider: &str,
        model: &str,
        messages: &[ChatMessage],
    ) -> Result<()> {
        let name = messages_file(session)?;
        let mut bytes = Vec::new();
        for message in messages {
            let line = HistoryLine::of(session, message);
            let line = match message.role {
                Role::User => line,
                Role::Assistant => line.said_by(provider, model),
            };
            bytes.extend(line_bytes(&line)?);
            bytes.push(b'\n');
        }
        ensure!(
            bytes.len() as u64 <= MAX_SESSION_BYTES,
            "the conversation is larger than {MAX_SESSION_BYTES} bytes"
        );
        Folder::create(&self.root, &FOLDER)?.replace(&name, &bytes)
    }

    /// The conversation as it can be sent to a model. Only reads.
    pub fn load(&self, session: &str) -> Result<Loaded> {
        let name = messages_file(session)?;
        let bytes = match self.folder()? {
            Some(folder) => folder.read(&name, MAX_SESSION_BYTES)?,
            None => None,
        };
        let Some(bytes) = bytes else {
            anyhow::bail!("there is no conversation '{session}' in this project");
        };
        Ok(load::read(&bytes))
    }

    /// `load`, to go on with the conversation: a call at its end that never got a result gets
    /// one in the file too, so that every later reader finds a complete conversation.
    pub fn resume(&self, session: &str) -> Result<Loaded> {
        let loaded = self.load(session)?;
        for result in &loaded.unanswered {
            self.append_tool_result(session, result)?;
        }
        Ok(loaded)
    }

    pub fn delete(&self, session: &str) -> Result<()> {
        let names = [messages_file(session)?, metadata_file(session)?];
        if let Some(folder) = self.folder()? {
            for name in names {
                folder.remove(&name)?;
            }
        }
        Ok(())
    }

    /// What was said, for a person to read. Tool calls are left out.
    pub fn export_markdown(
        &self,
        metadata: &SessionMetadata,
        messages: &[ChatMessage],
    ) -> Result<PathBuf> {
        ensure!(is_plain_id(&metadata.session_id), "not a session name");
        let name = format!("{}.md", metadata.session_id);
        let mut text = format!(
            "# {}\n\n- Provider: `{}`\n- Model: `{}`\n- Updated: `{}`\n\n",
            summary::one_line(&metadata.title),
            metadata.provider,
            metadata.model,
            metadata.updated_at
        );
        for message in messages.iter().filter(|m| !m.content.is_empty()) {
            let who = match message.role {
                Role::User => "You",
                Role::Assistant => "Yana",
            };
            text.push_str(&format!("## {who}\n\n{}\n\n", message.content));
        }
        let folder = Folder::create(&self.root, &EXPORTS)?;
        folder.replace(&name, text.as_bytes())?;
        Ok(folder.path_of(&name))
    }

    fn folder(&self) -> Result<Option<Folder>> {
        Folder::open(&self.root, &FOLDER)
    }
}

fn line_bytes(line: &HistoryLine) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(line)?;
    ensure!(
        bytes.len() <= MAX_LINE_BYTES,
        "the message is larger than {MAX_LINE_BYTES} bytes and was not saved"
    );
    Ok(bytes)
}

/// The name can come from a command line: it must not lead out of the folder.
fn messages_file(session: &str) -> Result<String> {
    ensure!(is_plain_id(session), "not a session name");
    Ok(format!("{session}.jsonl"))
}

fn metadata_file(session: &str) -> Result<String> {
    ensure!(is_plain_id(session), "not a session name");
    Ok(format!("{session}.meta.json"))
}

fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod tests;
