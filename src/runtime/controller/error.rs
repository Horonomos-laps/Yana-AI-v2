use crate::runtime::AuthorityLayer;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnError {
    AuthorityDenied {
        authority: AuthorityLayer,
        reason: String,
    },
    Provider(String),
    DecisionReceiptFailed(String),
    ToolRoundLimit {
        limit: usize,
    },
    /// A signed execution record could not be written. `tool_ran` is false when the
    /// `Started` record failed (the tool was not run) and true when the completion failed.
    ReceiptFailed {
        reason: String,
        tool_ran: bool,
    },
    MultipleToolCallsUnsupported {
        count: usize,
    },
}

impl fmt::Display for TurnError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AuthorityDenied { authority, reason } => {
                write!(formatter, "{} denied the turn: {reason}", authority.label())
            }
            Self::Provider(message) => write!(formatter, "provider failed: {message}"),
            Self::ToolRoundLimit { limit } => {
                write!(formatter, "tool-call round limit reached ({limit})")
            }
            Self::ReceiptFailed {
                reason,
                tool_ran: false,
            } => {
                write!(formatter, "the tool did not run and its signed execution record could not be written: {reason}")
            }
            Self::ReceiptFailed {
                reason,
                tool_ran: true,
            } => {
                write!(formatter, "the tool ran, but its signed execution receipt could not be recorded, so the turn stopped: {reason}")
            }
            Self::MultipleToolCallsUnsupported { count } => {
                write!(
                    formatter,
                    "provider proposed {count} simultaneous tool calls"
                )
            }
            Self::DecisionReceiptFailed(reason) => {
                write!(formatter, "the tool did not run because its authority decision could not be recorded: {reason}")
            }
        }
    }
}

impl std::error::Error for TurnError {}
