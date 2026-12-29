//! Which files a shell command writes or deletes, in every command of the line.
//!
//! Over-collecting is fine (it costs a comparison), but the program anchors it: a read-only
//! `grep -r .` has no targets. Variables, braces and the input of `xargs` are followed as far as
//! the line itself shows them. Programs that write in ways of their own (`python -c`, `curl -o`,
//! `git checkout`) are not covered, nor are paths that only exist at run time (`$(...)`, `read`).

use super::shell_commands::{simple_commands, Simple, TooDeep};
use super::shell_expand::{TooMany, Variables};
use super::shell_programs::{effective, join, program, without_keywords};
use programs::{inside, operands, paths_written, Written};

pub use programs::is_writer;

/// A path a command writes to.
#[derive(Debug, PartialEq)]
pub struct Target {
    /// As written in the command.
    pub path: String,
    /// Other paths the same write can reach: other readings of a variable, below a folder a `cd`
    /// went to, or the new file when `path` is a folder that something is copied into.
    pub also: Vec<String>,
    /// Every reading, below the folder the command really runs in, and what happens there.
    pub places: Vec<(String, Below)>,
    /// The path whose files count against the limit, for commands that can hit many.
    pub counted: Option<String>,
}

/// What a command does to the files below a folder it names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Below {
    Untouched,
    /// Some of them are written or deleted. For the project folder itself this says too little:
    /// `cp -r dist/. .` and `find . -name x -delete` are ordinary commands.
    Some,
    /// All of them are gone from their place.
    All,
}

/// More paths than this in one command line are refused, not cut.
const MAX_PATHS: usize = 4096;

impl From<TooMany> for TooDeep {
    fn from(_: TooMany) -> Self {
        TooDeep
    }
}

pub fn write_targets(command: &str) -> Result<Vec<Target>, TooDeep> {
    let mut commands = simple_commands(command)?;
    let mut variables = Variables::new(|name| std::env::var(name).ok());
    // A `cd` may fail or end with its subshell, so a path is checked below each folder so far.
    let mut dirs: Vec<String> = Vec::new();
    let mut out: Vec<Target> = Vec::new();
    let mut paths = 0;
    for index in 0..commands.len() {
        commands[index].words = split_braces(&commands[index].words, &variables)?;
        let simple = &commands[index];
        variables.note(without_keywords(&simple.words))?;
        for dir in cd_folders(simple) {
            for dir in variables.readings(&dir)? {
                if !dir.is_empty() && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
        let mut written = paths_written(simple, index == 0);
        written.extend(from_variable(simple, &variables)?);
        written.extend(piped::paths_written(&commands[..=index])?);
        for one in written {
            let target = target(one, simple, &variables, &dirs)?;
            paths += target.also.len() + target.places.len();
            if paths > MAX_PATHS {
                return Err(TooDeep);
            }
            out.push(target);
        }
    }
    Ok(out)
}

fn target(
    written: Written,
    simple: &Simple,
    variables: &Variables,
    dirs: &[String],
) -> Result<Target, TooDeep> {
    let folders = path_readings(&written.path, variables)?;
    let mut found: Vec<(String, Below)> = folders
        .iter()
        .map(|folder| (folder.clone(), written.below))
        .collect();
    for source in &written.sources {
        for source in path_readings(source, variables)? {
            found.extend(
                folders
                    .iter()
                    .map(|folder| (inside(folder, &source), written.below_new)),
            );
            if found.len() > MAX_PATHS {
                return Err(TooDeep);
            }
        }
    }
    let mut places = Vec::new();
    // A variable without a known value may be empty, but `rm -r "$F"` and `cd "$D"` are not
    // written to mean the current folder.
    let unknown = |written: &str, reading: &str| reading.is_empty() && !written.is_empty();
    found.retain(|(path, _)| !unknown(&written.path, path));
    for dir in variables.readings(&simple.dir)? {
        if unknown(&simple.dir, &dir) {
            continue;
        }
        places.extend(found.iter().map(|(path, below)| (join(&dir, path), *below)));
    }
    let elsewhere = found
        .iter()
        .flat_map(|(path, _)| dirs.iter().map(move |dir| join(dir, path)));
    let readings = found.iter().skip(1).map(|(path, _)| path.clone());
    let also = readings.chain(elsewhere).collect();
    let counted = written.many.then(|| join(&simple.dir, &written.path));
    Ok(Target {
        path: written.path,
        also,
        places,
        counted,
    })
}

/// `R="rm -r"; $R folder`: the program itself comes from a variable.
fn from_variable(simple: &Simple, variables: &Variables) -> Result<Vec<Written>, TooDeep> {
    let mut out = Vec::new();
    if let Some((head, arguments)) = effective(&simple.words).split_first() {
        if head.starts_with('$') {
            for reading in variables.readings(head)? {
                let mut words: Vec<String> = reading.split_whitespace().map(String::from).collect();
                words.extend_from_slice(arguments);
                out.extend(programs::by_program(effective(&words), false));
            }
        }
    }
    Ok(out)
}

/// The readings of a path, and the parts of a reading that a shell would split at spaces:
/// `F="a b"; rm $F` removes two files.
fn path_readings(path: &str, variables: &Variables) -> Result<Vec<String>, TooDeep> {
    let mut all = variables.readings(path)?;
    let parts: Vec<String> = all
        .iter()
        .skip(1)
        .filter(|reading| reading.contains(char::is_whitespace))
        .flat_map(|reading| reading.split_whitespace())
        .map(String::from)
        .collect();
    all.extend(parts);
    Ok(all)
}

/// `cp f{,.bak}` has two operands, and only the second one is written. Words with a variable
/// are left whole: which part comes from it is not known yet.
fn split_braces(words: &[String], variables: &Variables) -> Result<Vec<String>, TooDeep> {
    let mut out = Vec::new();
    for word in words {
        if !word.contains('{') || word.contains(['$', ' ']) {
            out.push(word.clone());
            continue;
        }
        let mut readings = variables.readings(word)?;
        if readings.len() > 1 {
            readings.remove(0);
        }
        out.append(&mut readings);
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

mod piped;
mod programs;
#[cfg(test)]
mod tests;
