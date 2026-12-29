//! Which folder each command of the line runs in.

use super::super::shell_commands::{cd_operand, After, Simple, TooDeep, NEW_FOLDER};
use super::super::shell_expand::Variables;
use super::super::shell_programs::{effective, join, program};
use std::collections::HashMap;
use std::path::PathBuf;

pub(super) struct Folders {
    here: PathBuf,
    /// What each folder of the line stood for when a `cd` went there. A variable in it may mean
    /// something else by now.
    known: HashMap<String, Vec<String>>,
    /// Every folder so far, for when a `cd` may have failed.
    pub visited: Vec<String>,
    /// A `cd` that may fail: the commands joined to it with `&&` are still safe.
    pending: bool,
    /// Did the line take something away? Then a folder that is there now may be gone at its `cd`.
    removed: bool,
    /// May the shell be in another folder than the line says?
    pub doubt: bool,
}

impl Folders {
    pub fn new() -> Self {
        Self {
            here: std::env::current_dir().unwrap_or_default(),
            known: HashMap::new(),
            visited: Vec::new(),
            pending: false,
            removed: false,
            doubt: false,
        }
    }

    /// The readings of the folder this command runs in; also sets `$PWD` to it.
    pub fn enter(
        &mut self,
        simple: &Simple,
        variables: &mut Variables,
    ) -> Result<Vec<String>, TooDeep> {
        if self.pending && simple.after != After::Success {
            self.pending = false;
            self.doubt = true;
        }
        if simple.dir.is_empty() {
            variables.forget("PWD");
            return Ok(vec![String::new()]);
        }
        let dirs = match self.known.get(&simple.dir) {
            Some(dirs) => dirs.clone(),
            None => variables.readings(&simple.dir)?,
        };
        let full = dirs.iter().map(|dir| self.full(dir));
        variables.set("PWD", full.collect(), !self.doubt)?;
        Ok(dirs)
    }

    /// Notes where a `cd` goes. It is certain when it surely runs and the folder is there.
    pub fn leave(
        &mut self,
        simple: &Simple,
        dirs: &[String],
        variables: &Variables,
    ) -> Result<(), TooDeep> {
        let Some((first, arguments)) = effective(&simple.words).split_first() else {
            return Ok(());
        };
        let head = program(first);
        self.removed |= matches!(head.as_str(), "rm" | "rmdir" | "mv" | "find" | "unlink");
        if !matches!(head.as_str(), "cd" | "pushd") {
            return Ok(());
        }
        let to = cd_operand(arguments);
        if to == "-" {
            return Ok(());
        }
        let mut targets = Vec::new();
        for reading in variables.readings(to)? {
            // An unknown variable may be empty, but `cd "$D"` is not written to mean `cd ""`.
            if !reading.is_empty() {
                // The folder of an earlier `cd` that failed is not above this one.
                self.visited.push(reading.clone());
                targets.extend(dirs.iter().map(|dir| join(dir, &reading)));
            }
        }
        let there = |dir: &String| dir.contains(NEW_FOLDER) || self.here.join(dir).is_dir();
        // The words as written are among them; `~` or a variable is not a real folder.
        let real = |dir: &&String| {
            dir.contains(NEW_FOLDER) || !(dir.starts_with('~') || dir.contains('$'))
        };
        let mut real = targets.iter().filter(real).peekable();
        let certain = real.peek().is_some() && real.all(there);
        if !(certain && simple.sure) || self.removed {
            self.pending = true;
        }
        if targets.len() > super::MAX_PATHS {
            return Err(TooDeep);
        }
        for dir in &targets {
            if !self.visited.contains(dir) {
                self.visited.push(dir.clone());
            }
        }
        self.known.insert(join(&simple.dir, to), targets);
        Ok(())
    }

    fn full(&self, dir: &str) -> String {
        self.here.join(dir).to_string_lossy().into_owned()
    }
}
