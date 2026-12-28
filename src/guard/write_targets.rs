//! Which files a shell command writes or deletes, in every command of the line.
//!
//! Over-collecting is fine (it costs a comparison), but the program anchors it: a read-only
//! `grep -r .` has no targets. Programs that write in ways of their own (`python -c`, `curl -o`,
//! `git checkout`) are not covered, nor are paths built from variables or globs.

use super::shell_commands::{simple_commands, Simple, TooDeep};
use super::shell_programs::{effective, join, program};

/// A path a command writes to.
#[derive(Debug, PartialEq)]
pub struct Target {
    /// As written in the command.
    pub path: String,
    /// Other paths the same write can reach: below a folder a `cd` went to, or the new file
    /// when `path` is a folder that something is copied into.
    pub also: Vec<String>,
    /// The path whose files count against the limit, for commands that can hit many.
    pub counted: Option<String>,
}

const WRITERS: [&str; 16] = [
    "rm", "unlink", "shred", "truncate", "mv", "dd", "cp", "rsync", "install", "ln", "tee", "sed",
    "gsed", "perl", "find", "git",
];

pub fn is_writer(program: &str) -> bool {
    WRITERS.contains(&program)
}

pub fn write_targets(command: &str) -> Result<Vec<Target>, TooDeep> {
    let commands = simple_commands(command)?;
    // A `cd` may fail or end with its subshell, so a path is checked below each folder so far.
    let mut dirs: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (index, simple) in commands.iter().enumerate() {
        for dir in cd_folders(simple) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        for written in paths_written(simple, index == 0) {
            let mut also = written.new_files;
            let below: Vec<String> = std::iter::once(&written.path)
                .chain(&also)
                .flat_map(|path| dirs.iter().map(|dir| join(dir, path)))
                .collect();
            also.extend(below);
            let counted = written.many.then(|| join(&simple.dir, &written.path));
            out.push(Target {
                path: written.path,
                also,
                counted,
            });
        }
    }
    Ok(out)
}

/// The folder this command runs in, and the one it goes to when it is a `cd`.
fn cd_folders(simple: &Simple) -> Vec<String> {
    let mut dirs = vec![simple.dir.clone()];
    if let Some((first, arguments)) = effective(&simple.words).split_first() {
        if matches!(program(first).as_str(), "cd" | "pushd") {
            dirs.extend(operands(arguments).into_iter().next());
        }
    }
    dirs.retain(|dir| !dir.is_empty());
    dirs
}

struct Written {
    path: String,
    /// What appears inside when `path` is a folder.
    new_files: Vec<String>,
    /// Do the files below `path` count against the limit?
    many: bool,
}

fn each(paths: Vec<String>, many: bool) -> impl Iterator<Item = Written> {
    paths.into_iter().map(move |path| Written {
        path,
        new_files: Vec::new(),
        many,
    })
}

/// Copies and moves are counted only in the first command, as before this looked further:
/// `cd app && cp a src/` replaces one file, however many `src` holds.
fn paths_written(simple: &Simple, first: bool) -> Vec<Written> {
    let mut out: Vec<Written> = each(simple.sinks.clone(), true).collect();
    let Some((head, arguments)) = effective(&simple.words).split_first() else {
        return out;
    };
    match program(head).as_str() {
        "rm" | "unlink" | "shred" | "truncate" | "tee" => {
            out.extend(each(operands(arguments), true));
        }
        "dd" => {
            let files = arguments.iter().filter_map(|w| w.strip_prefix("of="));
            out.extend(each(files.map(String::from).collect(), true));
        }
        "mv" => {
            out.extend(each(operands(arguments), first));
            out.extend(copied(arguments, first));
        }
        "cp" | "rsync" | "install" | "ln" => out.extend(copied(arguments, first)),
        "sed" | "gsed" | "perl" if edits_in_place(arguments) => {
            out.extend(each(operands(arguments), true));
        }
        "find" if deletes(arguments) => out.extend(each(search_roots(arguments), true)),
        // `git clean` deletes untracked files across the worktree.
        "git" if arguments.first().is_some_and(|w| w == "clean") => {
            out.extend(each(vec![".".to_string()], true));
        }
        _ => {}
    }
    out
}

fn operands(arguments: &[String]) -> Vec<String> {
    let paths = arguments.iter().filter(|w| !w.starts_with('-'));
    paths.cloned().collect()
}

/// The destination: the last operand, or the folder given with `-t`. The new files are listed
/// too, because `cp x/settings.json .claude/` names only the folder.
fn copied(arguments: &[String], many: bool) -> Option<Written> {
    let mut sources = operands(arguments);
    let path = match target_folder(arguments) {
        Some(folder) => folder,
        None => sources.pop()?,
    };
    let inside = |source: &String| {
        let trimmed = source.trim_end_matches('/');
        join(&path, trimmed.rsplit('/').next().unwrap_or(trimmed))
    };
    let new_files = sources.iter().map(inside).collect();
    Some(Written {
        path,
        new_files,
        many,
    })
}

/// `-t folder`, `--target-directory folder` or `--target-directory=folder`.
fn target_folder(arguments: &[String]) -> Option<String> {
    let glued = |w: &String| w.strip_prefix("--target-directory=").map(String::from);
    if let Some(folder) = arguments.iter().find_map(glued) {
        return Some(folder);
    }
    let flag = arguments
        .iter()
        .position(|w| w == "-t" || w == "--target-directory")?;
    arguments.get(flag + 1).cloned()
}

/// `-i`, `-i.bak`, `-pi`, `--in-place`: but not an `i` in the value of another option.
fn edits_in_place(arguments: &[String]) -> bool {
    arguments.iter().any(|word| {
        if word.starts_with("--") {
            return word.starts_with("--in-place");
        }
        word.strip_prefix('-').is_some_and(|letters| {
            letters
                .chars()
                .take_while(|c| !matches!(c, 'e' | 'f' | 'I' | 'M' | 'm'))
                .any(|c| c == 'i')
        })
    })
}

fn deletes(arguments: &[String]) -> bool {
    let runs = |w: &str| matches!(w, "-exec" | "-execdir" | "-ok" | "-okdir");
    let removes = |w: &str| matches!(program(w).as_str(), "rm" | "unlink" | "shred" | "truncate");
    arguments.iter().any(|w| w == "-delete")
        || arguments
            .windows(2)
            .any(|pair| runs(&pair[0]) && removes(&pair[1]))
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

#[cfg(test)]
mod tests;
