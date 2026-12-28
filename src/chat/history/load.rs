//! From a file, perhaps a damaged one, to a conversation that a model service accepts.
//!
//! Every service refuses a conversation with a tool call that has no result, or a result without
//! its call. Both happen: the program can end while a person is still being asked, and a line
//! can be damaged. A missing result is filled in, and says that the outcome is unknown.

use super::line::{split, HistoryLine};
use crate::model::provider::{ChatMessage, Role};
use crate::model::tool::ToolResultRecord;

const INTERRUPTED: &str = "interrupted: the program ended before this tool call was resolved, or \
    its result was lost. The actual outcome is unknown; do not assume that it succeeded or failed.";

#[derive(Debug)]
pub struct Loaded {
    pub messages: Vec<ChatMessage>,
    /// Numbers of the lines that could not be read and were passed over. They stay in the file.
    pub damaged_lines: Vec<usize>,
    /// Results that were left out because their call is not there.
    pub lost_results: usize,
    /// Results filled in for calls at the end of the conversation.
    pub(super) unanswered: Vec<ToolResultRecord>,
}

pub(super) fn read(bytes: &[u8]) -> Loaded {
    let mut found = Vec::new();
    let mut damaged_lines = Vec::new();
    for (number, line) in split(bytes) {
        match HistoryLine::parse(line) {
            Some(line) => found.extend(line.into_message()),
            None => damaged_lines.push(number),
        }
    }
    let mut pairing = Pairing::default();
    for message in found {
        pairing.add(message);
    }
    let unanswered = pairing.fill_in();
    Loaded {
        messages: pairing.messages,
        damaged_lines,
        lost_results: pairing.lost_results,
        unanswered,
    }
}

#[derive(Default)]
struct Pairing {
    messages: Vec<ChatMessage>,
    /// Calls still without a result, in their order.
    open: Vec<String>,
    lost_results: usize,
}

impl Pairing {
    fn add(&mut self, message: ChatMessage) {
        if let Some(call) = &message.tool_call {
            self.open.push(call.id.clone());
        } else if let Some(result) = &message.tool_result {
            let Some(index) = self.open.iter().position(|id| *id == result.call_id) else {
                self.lost_results += 1;
                return;
            };
            self.open.remove(index);
        } else {
            self.fill_in();
        }
        self.messages.push(message);
    }

    /// Gives every open call a result.
    fn fill_in(&mut self) -> Vec<ToolResultRecord> {
        let results: Vec<ToolResultRecord> = self
            .open
            .drain(..)
            .map(|call_id| ToolResultRecord {
                call_id,
                output: INTERRUPTED.to_string(),
                is_error: true,
                denied: false,
            })
            .collect();
        self.messages
            .extend(results.iter().map(|result| ChatMessage {
                tool_result: Some(result.clone()),
                ..ChatMessage::text(Role::User, "")
            }));
        results
    }
}
