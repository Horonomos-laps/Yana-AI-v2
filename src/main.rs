//! `yana-guard`: runs one guard as a Claude Code (or Codex, Gemini, Cursor) hook.
//! It reads the tool-call payload on stdin and answers on stdout, exit code 2 blocks.

use clap::Parser;
use yana_guard::guard::{dispatch, GuardAction};

#[derive(Parser)]
#[command(name = "yana-guard", version, about = "Command and path guards for AI coding agents")]
struct Cli {
    #[command(subcommand)]
    action: GuardAction,
}

fn main() {
    dispatch(Cli::parse().action);
}
