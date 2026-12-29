//! Commands that change no file, folder or variable, so what the guard found out before them
//! still holds after them. Everything that is not listed counts as a change.

use super::super::shell_commands::Simple;
use super::super::shell_programs::{effective, program};

const READERS: [&str; 41] = [
    "[", "[[", "basename", "cat", "cd", "cut", "date", "diff", "dirname", "done", "du", "echo",
    "egrep", "esac", "exit", "false", "fgrep", "fi", "file", "grep", "head", "jq", "ls", "mkdir",
    "mktemp", "popd", "printf", "pushd", "pwd", "realpath", "set", "shopt", "sleep", "stat",
    "tail", "test", "tr", "true", "uname", "wc", "which",
];

pub(super) fn only_reads(simple: &Simple) -> bool {
    let words = effective(&simple.words);
    let reads = match words.first().map(|w| program(w)).as_deref() {
        None => true,
        Some("export" | "declare" | "local" | "typeset") => true,
        // `for f do rm "$f"` is one command here.
        Some("for") => !words.iter().any(|w| w == "do"),
        Some(head) => READERS.contains(&head),
    };
    reads && !simple.defines && writes_nowhere(simple)
}

/// No redirection, or only to `/dev/null`: any other one can fail, and then nothing runs.
pub(super) fn writes_nowhere(simple: &Simple) -> bool {
    simple.sinks.iter().all(|sink| sink == "/dev/null")
}

/// May a command of the line change variables, functions or `cd` itself out of sight?
pub(super) fn hides_changes(commands: &[Simple]) -> bool {
    commands.iter().any(|simple| {
        let words = effective(&simple.words);
        let head = words.first().map(|w| program(w)).unwrap_or_default();
        let read_only = matches!(head.as_str(), "declare" | "typeset" | "local")
            && words.iter().any(|w| w.starts_with('-'));
        simple.defines
            || read_only
            || simple.words.iter().any(|w| w == "function")
            || matches!(
                head.as_str(),
                "." | "source" | "eval" | "trap" | "readonly" | "alias" | "unset" | "setopt"
            )
    })
}

/// The variables that a command fills with something the line does not show.
pub(super) fn filled(simple: &Simple) -> &[String] {
    let words = effective(&simple.words);
    let fills = |w: &String| {
        let known = ["read", "getopts", "mapfile", "readarray", "printf", "let"];
        known.contains(&program(w).as_str())
    };
    if words.first().is_some_and(fills) {
        words
    } else {
        &[]
    }
}
