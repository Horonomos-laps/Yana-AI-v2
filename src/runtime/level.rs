//! Control levels: how much the agent may do without asking.
//!
//! A level only ever changes what has to be asked. It never touches the
//! floors (Giám Thị HALT, the capability table, protected configuration, what
//! `level_rules` calls dangerous): those are checked first and win at every
//! level. The verdict is a pure function of the level and the facts of one
//! call, so each level can be tested, and later replayed over old receipts.

use super::level_rules::{
    dangerous_command, is_opaque_command, is_safe_command, is_sensitive_path,
};
use crate::capability::command::tokenize_command;
use crate::capability::file_mutation::canonical_write_target;
use crate::capability::program_path::is_bare_name;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// From the strictest to the most autonomous. The order is meaningful: a
/// higher level approves everything a lower one does, and more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlLevel {
    /// 1. Everything that writes or reaches out is asked, every time.
    Strict,
    /// 2. As 1, and an answer the person chose to remember is honored.
    #[default]
    Remember,
    /// 3. Also edits ordinary files inside the project.
    ProjectEdits,
    /// 4. Also runs the short list of safe commands (status, build, test), where isolated.
    SafeCommands,
    /// 5. Also runs other commands, where isolated.
    Sandboxed,
}

impl ControlLevel {
    pub fn number(self) -> u8 {
        self as u8 + 1
    }

    pub fn from_number(number: u8) -> Option<Self> {
        match number {
            1 => Some(Self::Strict),
            2 => Some(Self::Remember),
            3 => Some(Self::ProjectEdits),
            4 => Some(Self::SafeCommands),
            5 => Some(Self::Sandboxed),
            _ => None,
        }
    }
}

/// What a level needs to know about one call.
pub struct CallFacts<'a> {
    /// The canonical capability name, such as `file.write` or `command.execute`.
    pub capability: &'a str,
    /// The command text, for `command.execute`.
    pub command: Option<&'a str>,
    /// The requested path, for a file write or patch.
    pub path: Option<&'a str>,
    pub root: &'a Path,
    pub sandboxed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelVerdict {
    /// The level does not approve this call: the usual approval applies.
    Ask,
    /// The level approves this call without asking.
    Allow,
}

/// What `level` decides for one call. Never `Allow` for anything dangerous.
pub fn verdict(level: ControlLevel, facts: &CallFacts) -> LevelVerdict {
    if level < ControlLevel::ProjectEdits {
        return LevelVerdict::Ask;
    }
    let approved = match facts.capability {
        "file.write" | "file.patch" => ordinary_project_file(facts),
        "command.execute" => command_is_approved(level, facts),
        _ => false,
    };
    if approved {
        LevelVerdict::Allow
    } else {
        LevelVerdict::Ask
    }
}

/// A short reason `level` did not approve a call, for the person who finds it
/// waiting. Only meaningful for a call `verdict` answered `Ask` to.
pub fn why_not(facts: &CallFacts) -> String {
    if let Some(command) = facts.command {
        if let Some(reason) = dangerous_command(command) {
            return reason;
        }
        if is_opaque_command(command) {
            return "a shell or interpreter runs whatever it is given".to_string();
        }
        if !facts.sandboxed {
            return "commands are not isolated, so none runs without the person".to_string();
        }
    }
    match facts.capability {
        "file.write" | "file.patch" => {
            "it writes a file the away mode does not cover (project structure, a secret, or a path that cannot be verified)"
        }
        "command.execute" => "the command is not on the short list the away mode runs on its own",
        _ => "this kind of action always needs the person",
    }
    .to_string()
}

/// What a grant the person gave their own app may cover without asking: a command
/// on the short safe list that stays inside the project, or an ordinary file of
/// the project. Everything else is asked, whatever the grant lists.
pub(super) fn app_grant_may_cover(facts: &CallFacts) -> bool {
    match facts.capability {
        "command.execute" => {
            facts.sandboxed
                && facts.command.is_some_and(|command| {
                    dangerous_command(command).is_none()
                        && !is_opaque_command(command)
                        && is_safe_command(command)
                        && stays_in_project(command, facts.root)
                })
        }
        "file.write" | "file.patch" => ordinary_project_file(facts),
        _ => false,
    }
}

/// Beginnings of options that write a file, load configuration, or name a program to run.
const REACHING_OPTIONS: &[&str] = &[
    "--ou",
    "-o",
    "--config",
    "-c",
    "-C",
    "-Z",
    "--exec",
    "-exec",
    "--toolexec",
    "-toolexec",
    "--ext-diff",
    "--textconv",
    "--pre",
    "--hostname-bin",
    "--no-index",
    "+",
    "--o=",
    // Follow links out of the folder, or read a file named inside the option.
    "-f",
    "--follow",
    "--dereference",
    // Carry flags, a program or an output file for the tool underneath.
    "-ldflags",
    "--ldflags",
    "-gccgoflags",
    "-gcflags",
    "-asmflags",
    "-vettool",
    "--vettool",
    "--emit",
    "--codegen",
    "--node-options",
    "--script-shell",
    "-coverprofile",
    "--coverprofile",
    "-memprofile",
    "-cpuprofile",
    "-blockprofile",
    "-mutexprofile",
    "-trace",
    "-outputdir",
];

/// The program is found by name (never a path, which the folder could supply), no
/// option reaches elsewhere, and every path given is inside the project.
fn stays_in_project(command: &str, root: &Path) -> bool {
    let Ok(tokens) = crate::capability::command::tokenize_command(command) else {
        return false;
    };
    let Some((program, arguments)) = tokens.split_first() else {
        return false;
    };
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let inside = |value: &str| {
        let path = Path::new(value);
        if path.is_absolute()
            || value.starts_with('~')
            || path
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        {
            return false;
        }
        // Judged where it really is: the nearest part that exists must be in the project.
        let full = root.join(path);
        let existing = full
            .ancestors()
            .find(|part| part.symlink_metadata().is_ok());
        existing.is_some_and(|part| {
            part.canonicalize()
                .is_ok_and(|real| real.starts_with(&root))
        })
    };
    // A value that could itself hold flags or a second path is not judged at all.
    let plain = |value: &str| !value.starts_with('-') && !value.contains(['=', ' ', '\t', '\n']);
    !program.contains(['/', '\\'])
        && arguments.iter().all(|argument| {
            if REACHING_OPTIONS
                .iter()
                .any(|option| argument.starts_with(option))
            {
                return false;
            }
            let Some(option) = argument.strip_prefix('-') else {
                return inside(argument) && !is_sensitive_path(Path::new(argument));
            };
            if let Some((_, value)) = option.split_once('=') {
                // An option's value may be written to: structure files are asked.
                return plain(value) && inside(value) && !is_sensitive_path(Path::new(value));
            }
            // Short options bundled together must not hide one that follows links or names a file.
            let bundle = !option.starts_with('-') && option.contains(['R', 'L', 'f', 'o']);
            !argument.contains('/') && !bundle
        })
}

/// An existing directory inside the project, a file that is not sensitive.
/// The path is judged where it really is: a symlink into `.github` is `.github`.
fn ordinary_project_file(facts: &CallFacts) -> bool {
    let Some(requested) = facts.path else {
        return false;
    };
    let Some(target) = canonical_write_target(facts.root, requested) else {
        return false;
    };
    let Ok(root) = facts.root.canonicalize() else {
        return false;
    };
    target
        .strip_prefix(&root)
        .is_ok_and(|relative| !is_sensitive_path(relative))
}

fn command_is_approved(level: ControlLevel, facts: &CallFacts) -> bool {
    let Some(command) = facts.command else {
        return false;
    };
    // A "safe" build or test still runs the folder's own code, so every command needs isolation.
    if !facts.sandboxed
        || level < ControlLevel::SafeCommands
        || dangerous_command(command).is_some()
        || is_opaque_command(command)
    {
        return false;
    }
    tokenize_command(command)
        .is_ok_and(|argv| argv.first().is_some_and(|program| is_bare_name(program)))
        && (is_safe_command(command) || level == ControlLevel::Sandboxed)
}

#[cfg(test)]
mod tests;
