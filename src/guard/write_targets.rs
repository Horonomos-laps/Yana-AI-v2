//! Which files a shell command writes or deletes, in every command of the line.
//!
//! Over-collecting is fine (it costs a comparison), but the program anchors it: a read-only
//! `grep -r .` has no targets. Variables, braces and the input of `xargs` are followed as far as
//! the line itself shows them. Programs that write in ways of their own (`python -c`, `curl -o`,
//! `git checkout`) are not covered, nor are paths that only exist at run time (`$(...)`, `read`).

use super::shell_commands::{simple_commands, Simple, TooDeep};
use super::shell_expand::{TooMany, Variables};
use super::shell_programs::{effective, without_keywords};
use folders::Folders;
use programs::{paths_written, Written};
use quiet::{filled, hides_changes};

pub use programs::is_writer;

/// A path a command writes to.
#[derive(Debug, PartialEq)]
pub struct Target {
    /// As written in the command.
    pub path: String,
    /// Every other path the same write can reach, as text: other readings of a variable, the new
    /// file when `path` is a folder that something is copied into, and all of them below the
    /// folders of earlier `cd` commands when one of those may have failed.
    pub also: Vec<String>,
    /// The same paths below the folder the command really runs in.
    pub places: Vec<Place>,
    /// Does it surely run in the folder of a `cd`? Then `path` as written says nothing.
    pub elsewhere: bool,
    /// The path whose files count against the limit, for commands that can hit many.
    pub counted: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub path: String,
    pub below: Below,
    /// The file or folder that is copied to `path`.
    pub from: Option<String>,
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
const MAX_PATHS: usize = 8192;

impl From<TooMany> for TooDeep {
    fn from(_: TooMany) -> Self {
        TooDeep
    }
}

pub fn write_targets(command: &str) -> Result<Vec<Target>, TooDeep> {
    let mut commands = simple_commands(command)?;
    let mut variables = Variables::new(|name| std::env::var(name).ok());
    // A function or `source` can change a variable or go to another folder out of sight.
    let hidden = hides_changes(&commands);
    let mut folders = Folders::new(hidden);
    let mut out: Vec<Target> = Vec::new();
    let mut paths = 0;
    for index in 0..commands.len() {
        commands[index].words = split_braces(&commands[index].words, &variables)?;
        let simple = &commands[index];
        let dirs = folders.enter(simple, &mut variables)?;
        let words = without_keywords(&simple.words);
        if simple.sure && !hidden {
            variables.note_sure(words)?;
        } else {
            variables.note(words)?;
        }
        filled(simple).iter().for_each(|var| variables.loosen(var));
        let mut written = paths_written(simple, index == 0);
        written.extend(from_variable(simple, &variables)?);
        written.extend(piped::paths_written(&commands[..=index])?);
        for one in written {
            let target = places::target(one, &dirs, &variables, &folders)?;
            paths += target.also.len() + target.places.len();
            if paths > MAX_PATHS {
                return Err(TooDeep);
            }
            out.push(target);
        }
        folders.leave(simple, &dirs, &variables)?;
    }
    Ok(out)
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

mod find;
mod folders;
mod options;
mod piped;
mod places;
mod programs;
mod quiet;
#[cfg(test)]
mod tests;
