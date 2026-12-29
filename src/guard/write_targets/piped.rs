//! Paths that reach a writing program through `xargs`: `echo f | xargs rm`.

use super::super::shell_commands::{simple_commands, Simple, TooDeep};
use super::super::shell_programs::{effective, is_shell, program, shell_script};
use super::programs::{by_program, operands, search_roots, Written};
use super::Below;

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
    let words = filled(words, &input, placeholder(wrappers));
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

/// The paths named by the commands that feed `last`, nearest first.
fn piped_words(last: &Simple, before: &[Simple]) -> Vec<String> {
    let mut out = Vec::new();
    let mut fed = last.piped;
    for simple in before.iter().rev() {
        if !fed {
            break;
        }
        fed = simple.piped;
        let Some((head, arguments)) = effective(&simple.words).split_first() else {
            continue;
        };
        let named = match program(head).as_str() {
            "find" => search_roots(arguments),
            // The first operand is what they look for.
            "grep" | "egrep" | "fgrep" | "rg" | "sed" | "awk" => {
                operands(arguments).into_iter().skip(1).collect()
            }
            _ => operands(arguments),
        };
        for word in named {
            // `echo "a b"` and `printf 'a\nb'` give more than one path.
            let parts = word.replace("\\n", " ").replace("\\0", " ");
            out.extend(parts.split_whitespace().map(String::from));
        }
    }
    out
}

/// The text that `xargs -I text` replaces.
fn placeholder(wrappers: &[String]) -> Option<&str> {
    let flag = wrappers.iter().position(|w| w.starts_with("-I"))?;
    match wrappers[flag].strip_prefix("-I") {
        Some("") | None => wrappers.get(flag + 1).map(String::as_str),
        glued => glued,
    }
}

/// The words of the command `xargs` runs, with its input in them.
fn filled(words: &[String], input: &[String], placeholder: Option<&str>) -> Vec<String> {
    let Some(mark) = placeholder.filter(|mark| !mark.is_empty()) else {
        return [words, input].concat();
    };
    let fill = |word: &String| -> Vec<String> {
        if word.contains(mark) {
            input.iter().map(|path| word.replace(mark, path)).collect()
        } else {
            vec![word.clone()]
        }
    };
    words.iter().flat_map(fill).collect()
}

#[cfg(test)]
mod tests;
