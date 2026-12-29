//! Which folder each command of the line runs in.
//!
//! A `cd` is only believed where the line proves it. Everywhere else a path is checked below
//! each folder of the line, and below the one the line started in.

use super::super::shell_commands::{cd_operand, After, Simple, TooDeep, NEW_FOLDER};
use super::super::shell_expand::Variables;
use super::super::shell_programs::{effective, join, program};
use super::quiet::{only_reads, writes_nowhere};
use std::collections::HashMap;
use std::path::PathBuf;

pub(super) struct Folders {
    here: PathBuf,
    /// What each folder of the line stood for when a `cd` went there. A variable in it may mean
    /// something else by now.
    known: HashMap<String, Vec<String>>,
    /// Every folder so far.
    pub visited: Vec<String>,
    /// A `cd` that may fail: only the commands joined to it with `&&` are safe from that.
    pending: bool,
    /// Has something run that could have changed files or folders?
    pub changed: bool,
    /// May functions, `source` and the like change what the line shows?
    hidden: bool,
    /// Did `cd -` or `popd` go to a folder that is only guessed?
    back: bool,
    /// Is the folder something else than the line shows, perhaps?
    pub doubt: bool,
    /// May the shell still be in an earlier folder, because a `cd` failed or did not run?
    pub failed: bool,
    /// Does `$PWD` in the environment name another folder than the one the guard runs in?
    strange_pwd: bool,
}

impl Folders {
    pub fn new(hidden: bool) -> Self {
        let here = std::env::current_dir().unwrap_or_default();
        let named = std::env::var_os("PWD").map(PathBuf::from);
        let same = named.is_some_and(|dir| {
            dir.is_absolute() && dir.canonicalize().ok() == here.canonicalize().ok()
        });
        Self {
            here,
            strange_pwd: !same,
            known: HashMap::new(),
            visited: Vec::new(),
            pending: false,
            changed: false,
            hidden,
            back: false,
            doubt: false,
            failed: false,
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
            self.lose();
        }
        if simple.dir.is_empty() {
            if !self.back && !self.hidden {
                // No `cd` so far, or a subshell with all of them has ended.
                (self.doubt, self.failed) = (false, false);
            }
            variables.forget("PWD");
            if self.strange_pwd {
                variables.set("PWD", vec![self.full("")], false)?;
            }
            return Ok(vec![String::new()]);
        }
        let dirs = match self.known.get(&simple.dir) {
            Some(dirs) => dirs.clone(),
            None => variables.readings(&simple.dir)?,
        };
        let earlier: Vec<String> = self.earlier().map(|dir| self.full(dir)).collect();
        let mut full: Vec<String> = dirs.iter().map(|dir| self.full(dir)).collect();
        if self.doubt {
            full.extend(earlier.iter().cloned());
        }
        variables.set("PWD", full, true)?;
        variables.set("OLDPWD", earlier, true)?;
        Ok(dirs)
    }

    /// The folder the line started in, and every one a `cd` named.
    pub fn earlier(&self) -> impl Iterator<Item = &str> {
        std::iter::once("").chain(self.visited.iter().map(String::as_str))
    }

    fn visit(&mut self, dir: &str) {
        if !self.visited.iter().any(|known| known == dir) {
            self.visited.push(dir.to_owned());
        }
    }

    fn lose(&mut self) {
        (self.doubt, self.failed) = (true, true);
    }

    /// Notes what this command means for the folder of the next ones.
    pub fn leave(
        &mut self,
        simple: &Simple,
        dirs: &[String],
        variables: &Variables,
    ) -> Result<(), TooDeep> {
        let words = effective(&simple.words);
        let head = words.first().map(|w| program(w)).unwrap_or_default();
        match head.as_str() {
            "cd" | "pushd" => self.go(simple, dirs, variables)?,
            "popd" => {
                self.back = true;
                self.lose();
            }
            _ => {}
        }
        self.changed |= !only_reads(simple);
        Ok(())
    }

    fn go(
        &mut self,
        simple: &Simple,
        dirs: &[String],
        variables: &Variables,
    ) -> Result<(), TooDeep> {
        let words = effective(&simple.words);
        let arguments = &words[1..];
        let to = cd_operand(arguments);
        if to == "-" {
            self.back = true;
            self.lose();
            return Ok(());
        }
        let mut targets = Vec::new();
        for reading in variables.readings(to)? {
            // An unknown variable may be empty, but `cd "$D"` is not written to mean `cd ""`.
            if !reading.is_empty() {
                // The folder of an earlier `cd` that failed is not above this one.
                self.visit(&reading);
                targets.extend(dirs.iter().map(|dir| join(dir, &reading)));
            }
        }
        if targets.len() > super::MAX_PATHS {
            return Err(TooDeep);
        }
        if !is_plain(simple) {
            self.lose();
        }
        let certain = variables.is_certain(to, NEW_FOLDER) && !self.hidden;
        self.believe(simple, certain, &targets);
        for dir in &targets {
            self.visit(dir);
        }
        self.known.insert(join(&simple.dir, to), targets);
        Ok(())
    }

    /// Is it sure that the shell is in one of `targets` now, and that the `cd` worked?
    fn believe(&mut self, simple: &Simple, certain: bool, targets: &[String]) {
        let real: Vec<&String> = match targets.len() {
            0 | 1 => targets.iter().collect(),
            // The words as written are among them; `~` or a variable is not a real folder.
            _ => (targets.iter()).filter(|dir| self.is_real(dir)).collect(),
        };
        let there = |dir: &&String| *dir == NEW_FOLDER || self.here.join(dir).is_dir();
        let in_new = |dir: &&String| dir.starts_with(NEW_FOLDER) && !dir.contains("..");
        let named = certain && !real.is_empty();
        if !(named && real.iter().all(|dir| there(dir) || in_new(dir))) {
            self.doubt = true;
        }
        let stays = simple.sure && writes_nowhere(simple) && !self.changed;
        if !(named && stays && real.iter().all(there)) {
            self.pending = true;
        }
    }

    fn is_real(&self, dir: &str) -> bool {
        let rest = dir.replace(NEW_FOLDER, "");
        !rest.contains('$') && !rest.contains('~')
    }

    fn full(&self, dir: &str) -> String {
        self.here.join(dir).to_string_lossy().into_owned()
    }
}

/// Does this `cd` run whenever the next command does, and go to the one folder it names?
fn is_plain(simple: &Simple) -> bool {
    let words = effective(&simple.words);
    let arguments = &words[1..];
    // An option, a second folder or a swap by `pushd` can mean anything.
    let bare_cd = arguments.is_empty() && program(&words[0]) == "cd";
    let one_folder = arguments.len() == 1 && !arguments[0].starts_with(['-', '+']);
    // `a || cd b && c` and `! cd b && c` run `c` without the `cd`.
    let joined = simple.after != After::Other && !simple.words.iter().any(|w| w == "!");
    (bare_cd || one_folder) && joined
}
