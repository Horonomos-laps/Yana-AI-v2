//! `run_command`: read a call, describe exactly what it would run, and run that.
//!
//! Whether it may run is decided elsewhere. Only a `Prepared` command can be run from here, and
//! one that the guard denies is never prepared, so a person is not even asked about it.

use super::super::visible::visible;
use crate::capability::command::validate_command;
use crate::capability::CommandOutcome;
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;

/// More than this cannot be judged at a glance. It is refused, not shown in part.
const MAX_COMMAND_CHARS: usize = 10_000;

/// Any other field is refused: a person would not see it, and the model expects it to count.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    argv: Vec<String>,
}

impl Prepared {
    /// The program and its arguments, as they will be passed on.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// The same on one line, quoted so that it is clear where each argument ends.
    pub fn shown(&self) -> String {
        visible(&shell_words::join(&self.argv))
    }
}

pub fn prepare_call(arguments_json: &str) -> Result<Prepared, String> {
    let arguments: Arguments = serde_json::from_str(arguments_json)
        .map_err(|error| format!("run_command needs only a command: {error}"))?;
    prepare(&arguments.command)
}

pub fn prepare(command: &str) -> Result<Prepared, String> {
    if command.chars().count() > MAX_COMMAND_CHARS {
        return Err(format!(
            "the command is longer than {MAX_COMMAND_CHARS} characters"
        ));
    }
    let validated = validate_command(command)?;
    match validated.guard_verdict {
        Some(reason) => Err(format!("the guard refuses this command: {reason}")),
        None => Ok(Prepared {
            argv: validated.argv,
        }),
    }
}

/// Must only be reached after the approval decision.
pub fn execute(
    root: &Path,
    prepared: &Prepared,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
) -> Result<CommandOutcome, String> {
    CommandOutcome::execute_with(root, &prepared.argv, timeout, cancelled).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown_is_what_would_run() {
        let prepared = prepare("git  commit -m 'two words' \"\"").unwrap();
        assert_eq!(prepared.argv(), ["git", "commit", "-m", "two words", ""]);
        assert_eq!(prepared.shown(), "git commit -m 'two words' ''");
        assert_eq!(
            shell_words::split(&prepared.shown()).unwrap(),
            prepared.argv()
        );
    }

    #[test]
    fn nothing_can_hide_in_it() {
        let shown = prepare("echo 'a\u{202e}b\nc\u{1b}[2K'").unwrap().shown();
        assert_eq!(shown, "echo 'a\\u{202e}b\\nc\\u{1b}[2K'");
    }

    #[test]
    fn what_the_guard_denies_is_never_prepared() {
        for command in ["rm -rf /tmp/x", "git push --force origin main"] {
            let refused = prepare(command).unwrap_err();
            assert!(refused.contains("guard refuses"), "{refused}");
        }
    }

    #[test]
    fn a_call_with_anything_unclear_is_refused() {
        assert!(prepare_call(r#"{"command":"ls"}"#).is_ok());
        for arguments in [
            "not json",
            "{}",
            r#"{"command":["ls"]}"#,
            r#"{"command":""}"#,
            r#"{"command":"ls","cwd":"/"}"#,
            r#"{"command":"ls","command":"id"}"#,
        ] {
            assert!(prepare_call(arguments).is_err(), "{arguments}");
        }
        let long = "a".repeat(MAX_COMMAND_CHARS);
        assert!(prepare(&long).is_ok());
        assert!(prepare(&format!("{long}a")).is_err());
    }
}
