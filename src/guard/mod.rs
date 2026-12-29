//! guard — native Rust ports of the highest-frequency PreToolUse hooks.
//!
//! Both hooks below run on (close to) every single tool call an agent makes.
//! The original `core/hooks/*.sh` implementations are correct but pay a real
//! performance + robustness tax on that hot path:
//!
//!   - `guard-destructive.sh` shells out to `jq` for JSON parsing and FAILS
//!     CLOSED (blocks every Bash command) if `jq` isn't installed — a real
//!     issue, not hypothetical (hit during the 2026-06-21 audit sandbox,
//!     which had no `jq`).
//!   - `token-budget-guard.sh` spawns a fresh Node.js process up to 5 times
//!     *per tool call* just to read/write two small JSON state files. Node
//!     startup alone is commonly 30-80ms; five of those per call adds up
//!     fast over a long agent session.
//!
//! These two subcommands do the same work in-process: no subprocess spawn,
//! no `jq`/Node dependency, same JSON state file formats (so a session can
//! freely mix bash-hook and Rust-hook invocations across different tool
//! calls without the state files diverging).
//!
//! `core/hooks/guard-destructive.sh` and `core/hooks/token-budget-guard.sh`
//! were updated to call `yana-rt guard ...` first when the binary is on
//! PATH, falling back to their original jq/Node logic unchanged otherwise —
//! so nothing breaks for anyone who hasn't built/installed yana-rt yet.

mod blast_paths;
mod blast_radius;
mod blast_reach;
mod destructive;
mod entry_point_check;
mod host;
pub(crate) mod key_paths;
pub mod lock;
mod mcp_targets;
mod path_patterns;
mod portable;
pub(crate) mod same_name;
mod self_mod;
mod shell_commands;
mod shell_expand;
mod shell_programs;
mod token_budget;
mod tool_paths;
mod write_targets;

use clap::Subcommand;
use host::Host;
pub use portable::check_command;
#[cfg(test)]
use portable::{
    has_adjacent_variable_splice, has_brace_expansion, is_git_force, is_git_push_to_main,
    is_git_reset_hard, is_rm_rf,
};
use serde::Deserialize;

#[derive(Subcommand)]
pub enum GuardAction {
    /// PreToolUse(Bash) — block destructive shell commands (rm -rf, force-push,
    /// DROP TABLE, npm publish...). Rust port of core/hooks/guard-destructive.sh
    /// — identical rules and deny messages, no `jq` dependency.
    Destructive {
        /// Which coding tool sends the payload: decides where the command is
        /// read from and how the deny is written.
        #[arg(long, value_enum, default_value_t = Host::Claude)]
        host: Host,
    },
    /// PreToolUse(.*) — token budget tracking + loop circuit breaker. Rust port
    /// of core/hooks/token-budget-guard.sh — same state files
    /// (token-budget.json / circuit-state.json), no Node.js spawn per check.
    TokenBudget {
        /// Tool name for this call (defaults to $CLAUDE_TOOL_NAME)
        #[arg(long)]
        tool: Option<String>,
    },
    /// PreToolUse(Bash) — block by CONSEQUENCE, not command name. Measures how
    /// many real files a write/delete-class command would hit (rm, find
    /// -delete, truncate, redirections, git clean...) and denies if it exceeds
    /// the blast-radius ceiling or targets a protected path. Catches the
    /// `find . -delete` / `git push origin +main` bypasses the regex-based
    /// `destructive` guard structurally cannot. Tunables: YANA_BLAST_MAX_FILES,
    /// YANA_BLAST_WALK_CAP, YANA_BLAST_PROTECTED.
    BlastRadius,
    /// PreToolUse(Write|Edit|str_replace) — quarantine writes to Yana AI's own
    /// safety surface (rules, hooks, gates, guard source, hook registry).
    /// Closes the gap blast_radius can't: a single str_replace on
    /// gates/truth_gate.md bypasses blast_radius (1 file < 50 limit) but is
    /// the most dangerous self-modification possible. Every denied attempt is
    /// appended to ledger/selfmod-tamper.log for audit.
    SelfMod,
    /// PostToolUse(Write|Edit|MultiEdit) — advisory reminder per
    /// core/rules/71-entry-point-verify-law.md: a write to a registered
    /// fragile entry-point file (scripts/yana-rt-wrapper.js by default,
    /// extend via YANA_ENTRY_POINT_PATHS) needs an independent verify-agent
    /// real-`exec()` pass, not just a diff re-read. Never denies (the write
    /// already happened by PostToolUse) — surfaces additionalContext only,
    /// same non-blocking shape as infra-review-reminder.sh.
    EntryPointCheck,
    /// Run a command with flock-v1 held for its entire lifetime. After lock
    /// acquisition the command replaces yana-rt, preserving argv, cwd,
    /// environment, signals, and the target's own exit behavior.
    LockWith {
        /// Resource identifier the lock name is derived from — usually the
        /// target file path the wrapped command reads/writes
        #[arg(long)]
        resource: String,
        /// Seconds to wait for the lock to become free before failing
        #[arg(long, default_value = "30")]
        timeout: u64,
        #[arg(trailing_var_arg = true, required = true)]
        command: Vec<String>,
    },
    /// Print the canonical flock-v1 identity and derived lock path.
    LockIdentity {
        #[arg(long)]
        resource: String,
    },
}

pub fn dispatch(action: GuardAction) {
    let code = match action {
        GuardAction::Destructive { host } => destructive::cmd_destructive(host),
        GuardAction::TokenBudget { tool } => token_budget::cmd_token_budget(tool),
        GuardAction::BlastRadius => blast_radius::cmd_blast_radius(),
        GuardAction::SelfMod => self_mod::cmd_self_mod(),
        GuardAction::EntryPointCheck => entry_point_check::cmd_entry_point_check(),
        GuardAction::LockWith {
            resource,
            timeout,
            command,
        } => lock::cmd_lock_with(&resource, timeout, &command),
        GuardAction::LockIdentity { resource } => lock::cmd_lock_identity(&resource),
    };
    std::process::exit(code);
}

#[derive(Deserialize, Default)]
struct HookEvent {
    #[serde(default)]
    tool_name: String,
    // Read by the parsing tests; the destructive guard now reads through `host`.
    #[serde(default)]
    #[cfg_attr(not(test), allow(dead_code))]
    tool_input: serde_json::Value,
}

fn deny_json(reason: &str) -> i32 {
    Host::Claude.deny(reason)
}

#[cfg(test)]
mod inline_script_tests;

#[cfg(test)]
mod tests;
