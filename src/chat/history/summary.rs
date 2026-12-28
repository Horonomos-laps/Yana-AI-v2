//! The list of recent sessions, for a person to choose from.

use super::line::{split, HistoryLine};
use super::{History, MAX_SESSION_BYTES};
use crate::capability::untrusted::printable;
use crate::chat::store::is_plain_id;
use crate::model::provider::Role;

const PREVIEW_CHARS: usize = 60;
const TITLE_CHARS: usize = 42;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub session_id: String,
    pub title: String,
    pub last_ts: String,
    /// Of the last answer.
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Messages with text.
    pub turn_count: usize,
    /// The start of the first question.
    pub preview: String,
}

impl History {
    /// The sessions that were changed last, newest first. One that cannot be read is left out,
    /// and so is one without a readable line.
    pub fn recent(&self, limit: usize) -> Vec<SessionSummary> {
        let folder = self.folder().ok().flatten();
        let mut files = folder.and_then(|f| f.files().ok()).unwrap_or_default();
        files.sort_by_key(|(_, changed)| std::cmp::Reverse(*changed));
        files
            .iter()
            .filter_map(|(name, _)| name.strip_suffix(".jsonl"))
            .filter(|session| is_plain_id(session))
            .filter_map(|session| self.summary(session))
            .take(limit)
            .collect()
    }

    fn summary(&self, session: &str) -> Option<SessionSummary> {
        let name = format!("{session}.jsonl");
        let bytes = self.folder().ok()??.read(&name, MAX_SESSION_BYTES).ok()??;
        let mut lines = split(&bytes)
            .filter_map(|(_, line)| HistoryLine::parse(line))
            .peekable();
        lines.peek()?;
        // The file's name decides which session it is, not what a line says.
        let mut summary = SessionSummary {
            session_id: session.to_string(),
            title: String::new(),
            last_ts: String::new(),
            provider: None,
            model: None,
            turn_count: 0,
            preview: String::new(),
        };
        lines.for_each(|line| summary.add(line));
        summary.title = match self.load_metadata(session) {
            Ok(metadata) => one_line(&metadata.title),
            Err(_) => derive_title(&summary.preview),
        };
        Some(summary)
    }
}

impl SessionSummary {
    fn add(&mut self, line: HistoryLine) {
        self.last_ts = one_line(&line.ts);
        if line.content.is_empty() {
            return;
        }
        self.turn_count += 1;
        match line.role {
            Role::User if self.preview.is_empty() => {
                let start: String = line.content.chars().take(PREVIEW_CHARS).collect();
                self.preview = one_line(&start);
            }
            Role::User => {}
            Role::Assistant => {
                self.provider = line.provider.as_deref().map(one_line);
                self.model = line.model.as_deref().map(one_line);
            }
        }
    }
}

/// These texts are printed to a terminal, and the file may not be ours.
pub(super) fn one_line(text: &str) -> String {
    printable(text).replace('\n', " ")
}

pub fn derive_title(first_message: &str) -> String {
    let words: Vec<&str> = first_message.split_whitespace().collect();
    let words = one_line(&words.join(" "));
    if words.is_empty() {
        return "New conversation".to_string();
    }
    let mut title: String = words.chars().take(TITLE_CHARS).collect();
    if words.chars().count() > TITLE_CHARS {
        title.push('…');
    }
    title
}
