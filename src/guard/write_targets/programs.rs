//! What each program writes, read from its arguments.

use super::super::shell_commands::Simple;
use super::super::shell_programs::{effective, join, program};
use super::options::{
    edits_in_place, has_letter, has_long, operands, recursive, target_folder, values,
    without_values, Valued, COPY, INSTALL, RSYNC,
};
use super::{find, Below};

const WRITERS: [&str; 17] = [
    "rm", "unlink", "shred", "truncate", "mv", "dd", "cp", "rsync", "install", "ln", "tee", "sed",
    "gsed", "perl", "find", "git", "trash",
];

pub fn is_writer(program: &str) -> bool {
    WRITERS.contains(&program)
}

pub(super) struct Written {
    pub path: String,
    /// What is copied into `path`, if that is a folder.
    pub sources: Vec<String>,
    /// Do the files below `path` count against the limit?
    pub many: bool,
    pub below: Below,
    /// Are whole folders copied, over the ones that are there?
    pub over: bool,
}

pub(super) fn each(paths: Vec<String>, many: bool, below: Below) -> impl Iterator<Item = Written> {
    paths.into_iter().map(move |path| Written {
        path,
        sources: Vec::new(),
        many,
        below,
        over: false,
    })
}

/// Copies and moves are counted only in the first command, as before this looked further:
/// `cd app && cp a src/` replaces one file, however many `src` holds.
pub(super) fn paths_written(simple: &Simple, first: bool) -> Vec<Written> {
    let mut out: Vec<Written> = each(simple.sinks.clone(), true, Below::Untouched).collect();
    out.extend(by_program(effective(&simple.words), first));
    out
}

/// `words` start with the program itself.
pub(super) fn by_program(words: &[String], first: bool) -> Vec<Written> {
    let Some((head, arguments)) = words.split_first() else {
        return Vec::new();
    };
    match program(head).as_str() {
        "rm" => each(operands(arguments), true, removed(arguments)).collect(),
        "trash" => each(operands(arguments), true, Below::All).collect(),
        "unlink" | "shred" | "truncate" | "tee" => {
            each(operands(arguments), true, Below::Untouched).collect()
        }
        "dd" => {
            let files = arguments.iter().filter_map(|w| w.strip_prefix("of="));
            each(files.map(String::from).collect(), true, Below::Untouched).collect()
        }
        "mv" => moved(arguments, first),
        "cp" => {
            let mut to = copied_with(arguments, &COPY, first);
            if let Some(to) = &mut to {
                to.over = recursive(arguments);
            }
            to.into_iter().collect()
        }
        "ln" => {
            let mut to = copied_with(arguments, &COPY, first);
            if let Some(to) = to.as_mut().filter(|to| to.sources.is_empty()) {
                // `ln -s ../a` makes `a` here.
                to.path = inside("", &to.path);
            }
            to.into_iter().collect()
        }
        "install" => {
            let to = copied_with(arguments, &INSTALL, first);
            to.into_iter().collect()
        }
        "rsync" => synchronized(arguments, first),
        "sed" | "gsed" | "perl" if edits_in_place(arguments) => {
            each(operands(arguments), true, Below::Untouched).collect()
        }
        "find" => find::paths_written(arguments),
        "git" => by_git(arguments),
        _ => Vec::new(),
    }
}

/// `git clean` deletes untracked files across the worktree; `git rm` and `git mv` act on the
/// files themselves.
fn by_git(arguments: &[String]) -> Vec<Written> {
    if let Some((_, options)) = arguments.split_first().filter(|(w, _)| *w == "clean") {
        let dry_run = has_letter(options, &['n']) || has_long(options, "--dry-run");
        let mut paths = operands(options);
        if paths.is_empty() {
            paths.push(".".to_string());
        }
        paths.retain(|_| !dry_run);
        return each(paths, true, Below::Untouched).collect();
    }
    let mut rest = arguments;
    let mut folder = "";
    while let Some((option, after)) = rest.split_first().filter(|(w, _)| w.starts_with('-')) {
        let has_value = matches!(option.as_str(), "-C" | "-c" | "--git-dir" | "--work-tree");
        if option == "-C" {
            folder = after.first().map_or("", String::as_str);
        }
        rest = after.get(usize::from(has_value)..).unwrap_or(&[]);
    }
    let Some((command, arguments)) = rest.split_first() else {
        return Vec::new();
    };
    let mut out = match command.as_str() {
        "rm" if !has_long(arguments, "--cached") => {
            each(operands(arguments), false, removed(arguments)).collect()
        }
        "mv" => moved(arguments, false),
        _ => Vec::new(),
    };
    for written in &mut out {
        written.path = join(folder, &written.path);
    }
    out
}

/// Without `-r`, `rm` refuses a folder.
fn removed(arguments: &[String]) -> Below {
    if has_letter(arguments, &['r', 'R']) || has_long(arguments, "--recursive") {
        Below::All
    } else {
        Below::Untouched
    }
}

/// The sources leave their place, with everything below them; the destination is written.
fn moved(arguments: &[String], first: bool) -> Vec<Written> {
    let destination = copied_with(arguments, &COPY, first);
    let sources = destination.as_ref().map(|to| to.sources.clone());
    let mut out: Vec<Written> = each(sources.unwrap_or_default(), first, Below::All).collect();
    out.extend(destination);
    out
}

fn synchronized(arguments: &[String], first: bool) -> Vec<Written> {
    // Its `-t` keeps times and names no folder.
    let long = |w: &String| !w.starts_with('-') || w.starts_with("--");
    let mut rest = without_values(arguments, &RSYNC);
    rest.retain(long);
    let Some(mut to) = copied(&rest, first) else {
        return Vec::new();
    };
    to.over = recursive(arguments);
    // `--delete`, `--delete-after`, `--del`: what the source does not have goes away.
    if to.over && rest.iter().any(|w| w.starts_with("--del")) {
        to.below = Below::All;
    }
    let taken = if rest.iter().any(|w| w == "--remove-source-files") {
        to.sources.clone()
    } else {
        Vec::new()
    };
    let mut out: Vec<Written> = each(taken, false, Below::All).collect();
    out.push(to);
    out
}

/// The destination: the last operand, or the folder given with `-t`. The sources are kept
/// too, because `cp x/settings.json .claude/` names only the folder.
fn copied(arguments: &[String], many: bool) -> Option<Written> {
    let mut sources = operands(arguments);
    let path = match target_folder(arguments) {
        Some(folder) => {
            sources.retain(|source| *source != folder);
            folder
        }
        None => sources.pop()?,
    };
    Some(Written {
        path,
        sources,
        many,
        below: Below::Untouched,
        over: false,
    })
}

/// `copied` for options that have a value on one system and none on another: `-S` of `cp` and
/// `install`. The value may be a source.
fn copied_with(arguments: &[String], valued: &Valued, many: bool) -> Option<Written> {
    let mut to = copied(&without_values(arguments, valued), many)?;
    to.sources.extend(values(arguments, valued));
    Some(to)
}

/// Where `source` ends up when it is copied into `folder`. The content of `source/.` lands in
/// the folder itself.
pub(super) fn inside(folder: &str, source: &str) -> String {
    let trimmed = source.trim_end_matches('/');
    match trimmed.rsplit('/').next().unwrap_or(trimmed) {
        "." => folder.to_string(),
        name => join(folder, name),
    }
}
