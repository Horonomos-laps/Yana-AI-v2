//! Whether a lease's own `allow` and `deny` lists cover one command.

use super::Lease;
use crate::capability::command::tokenize_command;

/// Marks an `allow` entry as an exact-command grant. It lives in the entry text and not in a new
/// field on purpose: a build that predates the marker reads `exact:git status` as a prefix whose
/// first token is `exact:git`, which matches no real command, so a rollback loses the grant and
/// never widens it.
pub(super) const EXACT_PREFIX: &str = "exact:";

/// `entry`'s tokens are a whole-token prefix of the command's: `cargo test` covers
/// `cargo test --release` and not `cargo testing-tool`. False when either side cannot be parsed.
pub fn command_matches(entry: &str, command_text: &str) -> bool {
    match (tokenize_command(entry), tokenize_command(command_text)) {
        (Ok(entry), Ok(command)) => command.starts_with(&entry),
        _ => false,
    }
}

fn allow_entry_matches(entry: &str, command_text: &str) -> bool {
    let Some(exact) = entry.strip_prefix(EXACT_PREFIX) else {
        return command_matches(entry, command_text);
    };
    match (tokenize_command(exact), tokenize_command(command_text)) {
        (Ok(exact), Ok(command)) => exact == command,
        _ => false,
    }
}

/// A deny entry that cannot be read denies everything: whoever wrote it meant to refuse something,
/// and skipping it would silently allow that.
pub(super) fn deny_entry_matches(entry: &str, command_text: &str) -> bool {
    tokenize_command(entry).is_err() || command_matches(entry, command_text)
}

/// True as well when the call has no command to check; the callers refuse a `command.execute`
/// call without one.
pub(super) fn lease_scope_allows(lease: &Lease, command_text: Option<&str>) -> bool {
    let Some(text) = command_text else {
        return true;
    };
    !lease
        .deny
        .iter()
        .any(|entry| deny_entry_matches(entry, text))
        && lease
            .allow
            .iter()
            .any(|entry| allow_entry_matches(entry, text))
}
