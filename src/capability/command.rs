//! How a command is read: one tokenizer for running it, judging it and matching it to a lease.

use super::error::CapabilityError;

/// Set in the environment of every command the agent runs. `yana-rt trust allow` refuses to run
/// with it set: confirming a configuration is for a person. This is defence in depth, not a
/// barrier (a command can remove the variable); the barrier is that a command needs a person's
/// approval to run at all.
pub const AGENT_CHILD_ENV: &str = "YANA_AGENT_CHILD";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedCommand {
    pub argv: Vec<String>,
    pub guard_verdict: Option<&'static str>,
}

/// The canonical command tokenizer. Lease scopes are matched with this same function, so an
/// `allow` or `deny` entry is compared on the token boundaries the command will really be split
/// on, not on those of a second parser that could disagree.
pub fn tokenize_command(command: &str) -> Result<Vec<String>, CapabilityError> {
    let argv = shell_words::split(command).map_err(|error| CapabilityError::CommandParseError {
        detail: error.to_string(),
    })?;
    if argv.is_empty() {
        return Err(CapabilityError::EmptyCommand);
    }
    Ok(argv)
}

/// Split a command and ask the guard about it. Never runs anything.
pub fn validate_command(command: &str) -> Result<ValidatedCommand, CapabilityError> {
    let argv = tokenize_command(command)?;
    Ok(ValidatedCommand {
        argv,
        guard_verdict: crate::guard::check_command(command),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_benign_command_is_split_and_not_denied() {
        let benign = validate_command("git status --short").unwrap();
        assert_eq!(benign.argv, ["git", "status", "--short"]);
        assert!(benign.guard_verdict.is_none());
    }

    #[test]
    fn destructive_commands_get_a_guard_verdict() {
        for command in [
            "rm -rf /tmp/x",
            "git push --force origin main",
            "python3 -c \"import os; os.system('rm -rf /')\"",
        ] {
            let verdict = validate_command(command).unwrap().guard_verdict;
            assert!(verdict.is_some(), "{command}");
        }
    }

    #[test]
    fn empty_and_unbalanced_commands_are_refused() {
        for empty in ["", "   "] {
            assert_eq!(validate_command(empty), Err(CapabilityError::EmptyCommand));
        }
        assert!(matches!(
            validate_command("echo \"unterminated"),
            Err(CapabilityError::CommandParseError { .. })
        ));
    }
}
