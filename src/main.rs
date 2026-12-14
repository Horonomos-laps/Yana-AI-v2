//! `yana-guard`: runs one guard as a Claude Code (or Codex, Gemini, Cursor) hook.
//! It reads the tool-call payload on stdin and answers on stdout, exit code 2 blocks.

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use yana_guard::audit;
use yana_guard::guard::{dispatch, GuardAction};

#[derive(Parser)]
#[command(
    name = "yana-guard",
    version,
    about = "Command and path guards for AI coding agents"
)]
struct Cli {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    #[command(flatten)]
    Guard(GuardAction),
    /// PostToolUse hook: append the tool call to the hash-chained audit log. Never blocks.
    AuditLog,
    /// Check the audit log chain. Exit 0 intact, 1 broken, 2 log missing or unreadable.
    AuditVerify {
        /// Log file; defaults to .claude/state/audit-chain.log under CLAUDE_PROJECT_DIR or the current directory
        #[arg(long)]
        log: Option<PathBuf>,
    },
}

fn main() {
    match Cli::parse().action {
        Action::Guard(action) => dispatch(action),
        Action::AuditLog => std::process::exit(audit::cmd_audit_log()),
        Action::AuditVerify { log } => std::process::exit(audit::cmd_audit_verify(log)),
    }
}
