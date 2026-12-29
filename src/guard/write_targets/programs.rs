//! What each program writes, read from its arguments.

use super::super::shell_commands::Simple;
use super::super::shell_programs::{effective, is_shell, join, program};
use super::Below;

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
    /// The same for the new files in `path`.
    pub below_new: Below,
}

fn each(paths: Vec<String>, many: bool, below: Below) -> impl Iterator<Item = Written> {
    paths.into_iter().map(move |path| Written {
        path,
        sources: Vec::new(),
        many,
        below,
        below_new: Below::Untouched,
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
        "cp" => copied(arguments, first, recursive(arguments))
            .into_iter()
            .collect(),
        "rsync" => {
            // Its `-t` keeps times and names no folder.
            let long = |w: &&String| !w.starts_with('-') || w.starts_with("--");
            let rest: Vec<String> = arguments.iter().filter(long).cloned().collect();
            copied(&rest, first, recursive(arguments))
                .into_iter()
                .collect()
        }
        "install" | "ln" => copied(arguments, first, false).into_iter().collect(),
        "sed" | "gsed" | "perl" if edits_in_place(arguments) => {
            each(operands(arguments), true, Below::Untouched).collect()
        }
        "find" if deletes(arguments) => {
            each(search_roots(arguments), true, found(arguments)).collect()
        }
        // Which files it changes depends on its tests, so they are not counted.
        "find" if runs_a_writer(arguments) => {
            each(search_roots(arguments), false, Below::Some).collect()
        }
        "git" => by_git(arguments),
        _ => Vec::new(),
    }
}

/// `git clean` deletes untracked files across the worktree; `git rm` and `git mv` act on the
/// files themselves.
fn by_git(arguments: &[String]) -> Vec<Written> {
    if arguments.first().is_some_and(|w| w == "clean") {
        return each(vec![".".to_string()], true, Below::Untouched).collect();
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

pub(super) fn operands(arguments: &[String]) -> Vec<String> {
    let paths = arguments.iter().filter(|w| !w.starts_with('-'));
    paths.cloned().collect()
}

/// Without `-r`, `rm` refuses a folder.
fn removed(arguments: &[String]) -> Below {
    if has_letter(arguments, &['r', 'R']) || has_long(arguments, "--recursive") {
        Below::All
    } else {
        Below::Untouched
    }
}

fn recursive(arguments: &[String]) -> bool {
    has_letter(arguments, &['r', 'R', 'a'])
        || has_long(arguments, "--recursive")
        || has_long(arguments, "--archive")
}

fn has_letter(arguments: &[String], letters: &[char]) -> bool {
    arguments
        .iter()
        .any(|w| w.starts_with('-') && !w.starts_with("--") && w.contains(letters))
}

fn has_long(arguments: &[String], option: &str) -> bool {
    // Programs accept a long option cut short: `--rec`.
    arguments
        .iter()
        .any(|w| w.len() > 4 && w.starts_with("--") && option.starts_with(w.as_str()))
}

/// The sources leave their place, with everything below them; the destination is written.
fn moved(arguments: &[String], first: bool) -> Vec<Written> {
    let destination = copied(arguments, first, false);
    let sources = destination.as_ref().map(|to| to.sources.clone());
    let mut out: Vec<Written> = each(sources.unwrap_or_default(), first, Below::All).collect();
    out.extend(destination);
    out
}

/// The destination: the last operand, or the folder given with `-t`. The sources are kept
/// too, because `cp x/settings.json .claude/` names only the folder.
fn copied(arguments: &[String], many: bool, recursive: bool) -> Option<Written> {
    let mut sources = operands(arguments);
    let path = match target_folder(arguments) {
        Some(folder) => {
            sources.retain(|source| *source != folder);
            folder
        }
        None => sources.pop()?,
    };
    // `cp -r agents .claude/` adds a folder; `cp -r new/. .claude` writes over what is there.
    let content = |source: &String| source.ends_with(['/', '*']) || source.ends_with("/.");
    let over = sources.iter().any(content) || arguments.iter().any(|w| w.starts_with("--del"));
    let some_if = |yes| if yes { Below::Some } else { Below::Untouched };
    Some(Written {
        path,
        sources,
        many,
        below: some_if(recursive && over),
        below_new: some_if(recursive),
    })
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

/// `-t folder`, `--target-directory folder` or `--target-directory=folder`.
fn target_folder(arguments: &[String]) -> Option<String> {
    let glued = |w: &String| w.strip_prefix("--target-directory=").map(String::from);
    if let Some(folder) = arguments.iter().find_map(glued) {
        return Some(folder);
    }
    let flag = arguments
        .iter()
        .position(|w| w.starts_with("-t") || w == "--target-directory")?;
    match arguments[flag].strip_prefix("-t") {
        Some(folder) if !folder.is_empty() => Some(folder.to_string()),
        _ => arguments.get(flag + 1).cloned(),
    }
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

/// What a shell or `perl -e` does with the files is not looked at: it may write them.
fn runs_a_writer(arguments: &[String]) -> bool {
    executed(arguments).any(|words| {
        let shell = words.first().is_some_and(|w| is_shell(&program(w)));
        // One level is enough: `find -exec find` is not a command anyone needs.
        let nested = words.first().is_some_and(|w| program(w) == "find");
        shell || nested || writes_what_is_found(words)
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
        matches!(
            w.as_str(),
            "-H" | "-L" | "-P" | "-E" | "-X" | "-x" | "-type" | "-depth" | "-d" | "-print"
        ) || matches!(w.as_str(), "-delete" | "-exec" | "-execdir" | "-mindepth")
    };
    let mut options = arguments
        .iter()
        .take_while(|w| *w != "-exec" && *w != "-execdir");
    if options.all(|w| !w.starts_with('-') || harmless(w)) {
        Below::All
    } else {
        Below::Some
    }
}

/// The folders `find` starts in: the operands before its first test.
pub(super) fn search_roots(arguments: &[String]) -> Vec<String> {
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
