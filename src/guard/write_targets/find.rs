//! What `find` deletes or changes.

use super::super::path_patterns::names;
use super::super::shell_commands::{simple_commands, Simple};
use super::super::shell_programs::{effective, is_shell, program, shell_script};
use super::programs::{by_program, each, Written};
use super::quiet::only_reads;
use super::Below;

pub(super) fn paths_written(arguments: &[String]) -> Vec<Written> {
    let counted = deletes(arguments);
    let roots = search_roots(arguments);
    let mut out = Vec::new();
    if runs_the_unknown(arguments) {
        out.extend(each(roots.clone(), false, Below::Some));
    }
    // Which files other programs change depends on the tests, so they are not counted.
    if !counted && !runs_a_writer(arguments) {
        return out;
    }
    // With `-name` only the files of that name are reached, at any depth.
    let (paths, below) = match (reached_by_name(arguments, &roots), counted) {
        (Some(paths), true) => (paths, Below::All),
        (Some(paths), false) => (paths, Below::Some),
        (None, true) => (roots, found(arguments)),
        (None, false) => (roots, Below::Some),
    };
    out.extend(each(paths, counted, below));
    out
}

/// The paths that `find` prints, for the command that reads them.
pub(super) fn paths_printed(arguments: &[String]) -> Vec<String> {
    let roots = search_roots(arguments);
    reached_by_name(arguments, &roots).unwrap_or(roots)
}

/// The paths with the names that `-name` asks for: below each root, and the root itself when it
/// has such a name. `None` when other files may be reached too.
fn reached_by_name(arguments: &[String], roots: &[String]) -> Option<Vec<String>> {
    let wanted = searched_names(arguments)?;
    let mut out = Vec::new();
    for root in roots {
        let root = root.trim_end_matches('/');
        let own = root.rsplit('/').next().unwrap_or(root);
        if own.contains(['$', '*', '?', '[', '{']) {
            return None;
        }
        if wanted.iter().any(|name| names(name, own, true)) {
            out.push(root.to_string());
        }
        out.extend(wanted.iter().map(|name| format!("{root}/**/{name}")));
    }
    Some(out)
}

/// The values of `-name`, if every way through the tests has one before something is done.
fn searched_names(arguments: &[String]) -> Option<Vec<&String>> {
    let mut out = Vec::new();
    let mut named = false;
    let mut words = arguments.iter().enumerate();
    while let Some((at, word)) = words.next() {
        match word.as_str() {
            "-name" | "-iname" => {
                let negated = at > 0 && is_not(&arguments[at - 1]);
                let (_, name) = words.next()?;
                if !negated {
                    // A backslash hides a letter from the comparison.
                    if name.contains('\\') {
                        return None;
                    }
                    out.push(name);
                    named = true;
                }
            }
            "-o" | "-or" if named => named = false,
            "-o" | "-or" | "," => return None,
            "(" if at > 0 && is_not(&arguments[at - 1]) => return None,
            word if is_action(word) && !named => return None,
            word if runs(word) => {
                // The words of the command are no tests.
                words.find(|(_, w)| *w == ";" || *w == "+")?;
            }
            _ => {}
        }
    }
    named.then_some(out)
}

fn is_not(word: &str) -> bool {
    matches!(word, "!" | "-not")
}

fn runs(word: &str) -> bool {
    matches!(word, "-exec" | "-execdir" | "-ok" | "-okdir")
}

fn is_action(word: &str) -> bool {
    runs(word) || word == "-delete" || word.starts_with("-print") || word.starts_with("-fprint")
}

fn deletes(arguments: &[String]) -> bool {
    let removes =
        |w: &String| matches!(program(w).as_str(), "rm" | "unlink" | "shred" | "truncate");
    arguments.iter().any(|w| w == "-delete")
        || executed(arguments).any(|words| words.first().is_some_and(removes))
}

/// The commands `find` runs: the words after each `-exec`.
fn executed(arguments: &[String]) -> impl Iterator<Item = &[String]> {
    let starts = arguments.iter().enumerate().filter(|(_, w)| runs(w));
    starts.map(|(at, _)| effective(&arguments[at + 1..]))
}

fn runs_a_writer(arguments: &[String]) -> bool {
    executed(arguments).any(|words| {
        script_of(words).map_or_else(
            || writes_what_is_found(words),
            |script| script.iter().any(names_what_is_found),
        )
    })
}

/// The commands of `sh -c '...'`; none when they cannot be read.
fn script_of(words: &[String]) -> Option<Vec<Simple>> {
    let (head, arguments) = words.split_first()?;
    let text = shell_script(arguments).filter(|_| is_shell(&program(head)))?;
    simple_commands(text).ok()
}

/// Does it write to a path made of `$0`, `$1`, `$@` or `{}`, which are the files found?
fn names_what_is_found(simple: &Simple) -> bool {
    let written = super::programs::paths_written(simple, false);
    written.iter().any(|one| one.path.contains(['$', '{']))
}

/// A shell script can write in many ways. It is harmless when each of its commands only reads,
/// or copies what is found to a fixed place without going to another folder first.
fn runs_the_unknown(arguments: &[String]) -> bool {
    executed(arguments).any(|words| {
        let head = words.first().map(|w| program(w)).unwrap_or_default();
        // Following a `find` run by a `find` could go on without end.
        if !is_shell(&head) {
            return head == "find";
        }
        let copies = |simple: &Simple| {
            simple.words[..].first().is_some_and(|w| w == "cp") && !names_what_is_found(simple)
        };
        script_of(words).is_none_or(|script| {
            let moves = script.iter().any(|simple| !simple.dir.is_empty());
            !(script.iter()).all(|simple| only_reads(simple) || (copies(simple) && !moves))
        })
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
    let harmless = |w: &String| {
        !w.starts_with('-') && w != "!"
            || is_action(w)
            || matches!(w.as_str(), "-H" | "-L" | "-P" | "-E" | "-X" | "-x")
            || matches!(w.as_str(), "-type" | "-depth" | "-d" | "-mindepth")
    };
    // In `-name a -prune -o -type f -delete` the last part takes all other files. A `-path` may
    // have kept the protected ones out.
    let by_path = |w: &String| w.contains("path") || w.contains("wholename") || w.contains("regex");
    let mut parts = arguments.split(|w| w == "-o" || w == "-or");
    let whole = parts.any(|part| {
        let tests = part.iter().position(|w| is_action(w));
        let removes = part.iter().any(|w| w == "-delete" || runs(w));
        removes && part[..tests.unwrap_or(part.len())].iter().all(harmless)
    });
    if whole && !arguments.iter().any(|w| w.starts_with('-') && by_path(w)) {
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
