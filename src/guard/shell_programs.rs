//! Which program a simple shell command really starts, behind `sudo`, `env A=b` or `if`.

use super::same_name::folded;
use super::write_targets::is_writer;
use std::path::Path;

const KEYWORDS: [&str; 10] = [
    "{", "}", "!", "if", "then", "elif", "else", "while", "until", "do",
];
/// Programs that run the command given as their arguments.
const WRAPPERS: [&str; 14] = [
    "time",
    "command",
    "builtin",
    "exec",
    "nohup",
    "sudo",
    "doas",
    "env",
    "nice",
    "xargs",
    "timeout",
    "stdbuf",
    "setsid",
    "caffeinate",
];
const SHELLS: [&str; 5] = ["sh", "bash", "zsh", "dash", "ksh"];

pub fn is_shell(program: &str) -> bool {
    SHELLS.contains(&program)
}

/// The program a word starts: without its folder, and in one case because macOS finds
/// `/bin/CP` too.
pub fn program(word: &str) -> String {
    folded(word.rsplit('/').next().unwrap_or(word))
}

/// The words from the program that does the work on: without keywords, assignments and
/// wrappers such as `sudo -u me`.
pub fn effective(words: &[String]) -> &[String] {
    let mut rest = words;
    while let Some((first, after)) = rest.split_first() {
        if KEYWORDS.contains(&first.as_str()) || is_assignment(first) {
            rest = after;
        } else if first == "function" {
            // `function name { command`
            rest = after.get(1..).unwrap_or(&[]);
        } else if WRAPPERS.contains(&program(first).as_str()) {
            // An option's value (`-u me`, `timeout 5`) must not pass for the program.
            let known = after.iter().position(|w| is_known(&program(w)));
            rest = &after[known.unwrap_or(0)..];
        } else {
            break;
        }
    }
    rest
}

/// The words after `if`, `then`, `{` and the like.
pub fn without_keywords(words: &[String]) -> &[String] {
    let keywords = |word: &&String| KEYWORDS.contains(&word.as_str());
    &words[words.iter().take_while(keywords).count()..]
}

fn is_known(program: &str) -> bool {
    is_writer(program) || is_shell(program) || WRAPPERS.contains(&program) || program == "eval"
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The text a shell runs: the argument after `-c` (also `-lc`).
pub fn shell_script(arguments: &[String]) -> Option<&String> {
    let flag = arguments
        .iter()
        .position(|w| w.starts_with('-') && !w.starts_with("--") && w.contains('c'))?;
    arguments[flag + 1..].iter().find(|w| !w.starts_with('-'))
}

/// `dir/path`, or `path` when that is absolute.
pub fn join(dir: &str, path: &str) -> String {
    Path::new(dir).join(path).to_string_lossy().into_owned()
}
