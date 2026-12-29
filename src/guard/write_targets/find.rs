//! What `find` deletes or changes.

use super::super::shell_commands::simple_commands;
use super::super::shell_programs::{effective, is_shell, program, shell_script};
use super::programs::{by_program, each, Written};
use super::Below;

pub(super) fn paths_written(arguments: &[String]) -> Vec<Written> {
    let counted = deletes(arguments);
    // Which files other programs change depends on the tests, so they are not counted.
    if !counted && !runs_a_writer(arguments) {
        return Vec::new();
    }
    let roots = search_roots(arguments);
    let names = searched_names(arguments);
    if names.is_empty() {
        let below = if counted {
            found(arguments)
        } else {
            Below::Some
        };
        return each(roots, counted, below).collect();
    }
    // With `-name` only the files of that name are reached, at any depth.
    let below = if counted { Below::All } else { Below::Some };
    each(below_roots(&roots, &names), counted, below).collect()
}

/// The paths that `find` prints, for the command that reads them.
pub(super) fn paths_printed(arguments: &[String]) -> Vec<String> {
    let roots = search_roots(arguments);
    let names = searched_names(arguments);
    if names.is_empty() {
        roots
    } else {
        below_roots(&roots, &names)
    }
}

fn below_roots(roots: &[String], names: &[&String]) -> Vec<String> {
    let below = |root: &String| {
        let root = root.trim_end_matches('/').to_string();
        names.iter().map(move |name| format!("{root}/**/{name}"))
    };
    roots.iter().flat_map(below).collect()
}

/// The values of `-name`, unless a `!` turns one round.
fn searched_names(arguments: &[String]) -> Vec<&String> {
    let mut names = Vec::new();
    for (at, word) in arguments.iter().enumerate() {
        if matches!(word.as_str(), "-name" | "-iname") {
            let before = arguments[..at].iter().rev().find(|w| *w != "(");
            if before.is_some_and(|w| w == "!" || w == "-not") {
                return Vec::new();
            }
            names.extend(arguments.get(at + 1));
        }
    }
    names
}

fn deletes(arguments: &[String]) -> bool {
    let removes =
        |w: &String| matches!(program(w).as_str(), "rm" | "unlink" | "shred" | "truncate");
    arguments.iter().any(|w| w == "-delete")
        || executed(arguments).any(|words| words.first().is_some_and(removes))
}

/// The commands `find` runs: the words after each `-exec`.
fn executed(arguments: &[String]) -> impl Iterator<Item = &[String]> {
    let runs = |w: &str| matches!(w, "-exec" | "-execdir" | "-ok" | "-okdir");
    let starts = arguments.iter().enumerate().filter(move |(_, w)| runs(w));
    starts.map(|(at, _)| effective(&arguments[at + 1..]))
}

fn runs_a_writer(arguments: &[String]) -> bool {
    executed(arguments).any(|words| {
        let head = words.first().map(|w| program(w)).unwrap_or_default();
        if is_shell(&head) {
            // The files are `$0`, `$1`, `$@` or `{}` in its script.
            let script = shell_script(&words[1..]).map(|text| simple_commands(text));
            return match script {
                Some(Ok(found)) => found.iter().any(|simple| {
                    let written = super::programs::paths_written(simple, false);
                    written.iter().any(|one| one.path.contains(['$', '{']))
                }),
                Some(Err(_)) => true,
                None => false,
            };
        }
        // Following a `find` run by a `find` could go on without end.
        head == "find" || writes_what_is_found(words)
    })
}

/// `-exec cp {} /tmp` only reads what is found.
fn writes_what_is_found(words: &[String]) -> bool {
    let end = words.iter().position(|w| w == ";" || w == "+");
    let words = &words[..end.unwrap_or(words.len())];
    let written = by_program(words, false);
    written.iter().any(|one| one.path.contains("{}"))
}

/// Does `find` take everything below its folders, or only what its tests leave?
fn found(arguments: &[String]) -> Below {
    let harmless = |w: &str| {
        matches!(
            w,
            "-H" | "-L" | "-P" | "-E" | "-X" | "-x" | "-type" | "-depth" | "-d" | "-print"
        ) || matches!(w, "-delete" | "-mindepth")
    };
    let before = |w: &&String| !matches!(w.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir");
    let mut tests = arguments.iter().take_while(before);
    if tests.all(|w| (!w.starts_with('-') && w != "!") || harmless(w)) {
        Below::All
    } else {
        Below::Some
    }
}

/// The folders `find` starts in: the operands before its first test.
fn search_roots(arguments: &[String]) -> Vec<String> {
    let option = |w: &&String| matches!(w.as_str(), "-H" | "-L" | "-P" | "-E" | "-X" | "-x");
    let roots: Vec<String> = arguments
        .iter()
        .skip_while(option)
        .take_while(|w| !w.starts_with('-') && !matches!(w.as_str(), "(" | "!"))
        .cloned()
        .collect();
    if roots.is_empty() {
        vec![".".to_string()]
    } else {
        roots
    }
}
