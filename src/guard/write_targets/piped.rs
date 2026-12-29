//! Paths that reach a writing program through `xargs`: `echo f | xargs rm`.

use super::super::shell_commands::{simple_commands, Simple, TooDeep};
use super::super::shell_programs::{effective, is_shell, program, shell_script};
use super::find::paths_printed;
use super::options::{has_letter, has_long, operands};
use super::programs::{by_program, Written};
use super::{Below, MAX_PATHS};

/// What the last of `commands` writes when `xargs` gives it the words that the commands before
/// it in the same pipeline name. Those are guesses at the real input, so they are compared with
/// the protected paths but do not count against the limit.
pub(super) fn paths_written(commands: &[Simple]) -> Result<Vec<Written>, TooDeep> {
    let Some((last, before)) = commands.split_last() else {
        return Ok(Vec::new());
    };
    let words = effective(&last.words);
    let wrappers = &last.words[..last.words.len() - words.len()];
    if words.is_empty() || !wrappers.iter().any(|w| program(w) == "xargs") {
        return Ok(Vec::new());
    }
    let input = piped_words(last, before);
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let words = filled(words, &input, placeholder(wrappers))?;
    let mut out = by_program(&words, false);
    if is_shell(&program(&words[0])) {
        if let Some(script) = shell_script(&words[1..]) {
            for simple in simple_commands(script)? {
                out.extend(super::paths_written(&simple, false));
            }
        }
    }
    for written in &mut out {
        written.many = false;
        // `find folder` and `git ls-files folder` name what is in it.
        written.below = Below::Some;
    }
    Ok(out)
}

/// No real pipeline is longer; without an end a long line would take seconds.
const MAX_STAGES: usize = 64;

/// The paths named by the commands that feed `last`, nearest first.
fn piped_words(last: &Simple, before: &[Simple]) -> Vec<String> {
    let mut out = Vec::new();
    let mut fed = last.piped;
    for simple in before.iter().rev().take(MAX_STAGES) {
        if !fed {
            break;
        }
        fed = simple.piped;
        let Some((head, arguments)) = effective(&simple.words).split_first() else {
            continue;
        };
        let lists = |letters| has_letter(arguments, letters) || has_long(arguments, "--files");
        let named = match program(head).as_str() {
            "find" => paths_printed(arguments),
            "echo" | "printf" | "ls" => operands(arguments),
            // The first operand is what they look for. Without `-l` they print content.
            "grep" | "egrep" | "fgrep" | "rg" if lists(&['l', 'L']) => {
                operands(arguments).into_iter().skip(1).collect()
            }
            "git" if arguments.first().is_some_and(|w| w == "ls-files") => {
                let files = operands(&arguments[1..]).into_iter();
                files.map(|path| tracked(&path)).collect()
            }
            _ => continue,
        };
        for word in named {
            // `echo "a b"` and `printf 'a\nb'` give more than one path.
            let parts = word.replace("\\n", " ").replace("\\0", " ");
            out.extend(parts.split_whitespace().map(String::from));
        }
    }
    out
}

/// In `git ls-files '*.md'` a star goes into folders too.
fn tracked(path: &str) -> String {
    match path.strip_prefix('*') {
        Some(rest) if !rest.contains('/') => format!("**/*{rest}"),
        _ => path.to_string(),
    }
}

/// The text that `xargs -I text` replaces, or `-J text` on macOS.
fn placeholder(wrappers: &[String]) -> Option<&str> {
    let glued = |w: &String| w.strip_prefix("-I").or(w.strip_prefix("-J")).map(str::len);
    let (at, length) = wrappers
        .iter()
        .enumerate()
        .find_map(|(at, w)| Some((at, glued(w)?)))?;
    if length == 0 {
        return wrappers.get(at + 1).map(String::as_str);
    }
    Some(&wrappers[at][2..])
}

/// The words of the command `xargs` runs, with its input in them.
fn filled(
    words: &[String],
    input: &[String],
    placeholder: Option<&str>,
) -> Result<Vec<String>, TooDeep> {
    let Some(mark) = placeholder.filter(|mark| !mark.is_empty()) else {
        return Ok([words, input].concat());
    };
    let places = words.iter().filter(|word| word.contains(mark)).count();
    if places * input.len() > MAX_PATHS {
        return Err(TooDeep);
    }
    let fill = |word: &String| -> Vec<String> {
        if word.contains(mark) {
            input.iter().map(|path| word.replace(mark, path)).collect()
        } else {
            vec![word.clone()]
        }
    };
    Ok(words.iter().flat_map(fill).collect())
}

#[cfg(test)]
mod tests;
