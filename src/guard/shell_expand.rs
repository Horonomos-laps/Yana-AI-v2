//! Collects possible paths from shell words whose quotes have been removed.

use expansion::Expansion;
use std::collections::{BTreeSet, HashMap, HashSet};
use text::{name, require, text_payload, too_long};

const READINGS: usize = 256;
const VALUES: usize = 64;
const LENGTH: usize = 4096;
const DECLARATIONS: [&str; 5] = ["export", "declare", "local", "readonly", "typeset"];

/// More readings of one word than the guard follows. The caller must refuse.
#[derive(Debug, PartialEq, Eq)]
pub struct TooMany;

type Spellings = BTreeSet<String>;
type Lookup = dyn Fn(&str) -> Option<String>;

pub struct Variables {
    lookup: Box<Lookup>,
    assigned: HashMap<String, Spellings>,
    /// Names whose value in the environment no longer counts.
    replaced: HashSet<String>,
}

impl Variables {
    /// `lookup` gives a variable of the environment the hook runs in.
    pub fn new(lookup: impl Fn(&str) -> Option<String> + 'static) -> Self {
        Self {
            lookup: Box::new(lookup),
            assigned: HashMap::new(),
            replaced: HashSet::new(),
        }
    }

    /// Gives a variable these values: in place of the old ones, or beside them.
    pub fn set(&mut self, var: &str, values: Vec<String>, instead: bool) -> Result<(), TooMany> {
        if instead {
            self.assigned.remove(var);
            self.replaced.insert(var.to_owned());
        }
        values
            .iter()
            .try_for_each(|value| self.remember(var, value))
    }

    /// Back to the value of the environment.
    pub fn forget(&mut self, var: &str) {
        self.assigned.remove(var);
        self.replaced.remove(var);
    }

    /// `note` for a command that surely runs: a new value takes the place of the old ones.
    pub fn note_sure(&mut self, words: &[String]) -> Result<(), TooMany> {
        let (kept, mut fresh) = (words, Variables::new(|_| None));
        fresh.note(kept)?;
        let only_assigns = words
            .first()
            .is_some_and(|first| first == "for" || DECLARATIONS.contains(&first.as_str()))
            || words.iter().all(|word| {
                let var = name(word);
                !var.is_empty() && word[var.len()..].starts_with(['=', '+'])
            });
        if !only_assigns {
            return self.note(words);
        }
        for (var, raws) in fresh.assigned {
            if words
                .iter()
                .any(|word| word.starts_with(&format!("{var}+=")))
            {
                self.note(words)?;
                continue;
            }
            // `F=$F/b` is read with the old value of F.
            let mut values = Spellings::new();
            for raw in raws {
                if text_payload(&raw) {
                    values.insert(raw);
                } else {
                    values.extend(Expansion::new(self).word(&raw, 0)?);
                }
            }
            self.set(&var, values.into_iter().collect(), true)?;
        }
        Ok(())
    }

    fn environment(&self, var: &str) -> Option<String> {
        if self.replaced.contains(var) {
            return None;
        }
        (self.lookup)(var)
    }

    /// Keeps the assignments of each simple command because any branch may run.
    pub fn note(&mut self, words: &[String]) -> Result<(), TooMany> {
        if let [head, var, keyword, items @ ..] = words {
            if head == "for" && keyword == "in" && !var.is_empty() && name(var) == var {
                return items.iter().try_for_each(|item| self.remember(var, item));
            }
        }
        let declaration = words
            .first()
            .is_some_and(|w| DECLARATIONS.contains(&w.as_str()));
        for word in &words[usize::from(declaration)..] {
            let var = name(word);
            match &word[var.len()..] {
                tail if !var.is_empty() && tail.starts_with('=') => {
                    self.remember(var, &tail[1..])?
                }
                tail if !var.is_empty() && tail.starts_with("+=") => {
                    let mut expand = Expansion::new(self);
                    let mut before = expand.values(var, 1)?;
                    if before.is_empty() {
                        before.insert(String::new());
                    }
                    let after = expand.word(&tail[2..], 0)?;
                    for reading in expand.join(before, &after)? {
                        self.remember(var, &reading)?;
                    }
                }
                _ if !declaration => break,
                _ => {}
            }
        }
        Ok(())
    }

    fn remember(&mut self, var: &str, value: &str) -> Result<(), TooMany> {
        require(!too_long(value) || text_payload(value))?;
        let env = self.environment(var);
        let values = self.assigned.entry(var.to_owned()).or_default();
        let env = env.filter(|v| v != value && !values.contains(v));
        require(values.contains(value) || values.len() + usize::from(env.is_some()) < VALUES)?;
        values.insert(value.to_owned());
        Ok(())
    }

    /// Every spelling to check, with the original word first.
    pub fn readings(&self, word: &str) -> Result<Vec<String>, TooMany> {
        if text_payload(word) {
            return Ok(vec![word.to_owned()]);
        }
        let mut found = Expansion::new(self).word(word, 0)?;
        found.remove(word);
        require(found.len() < READINGS)?;
        Ok(std::iter::once(word.to_owned()).chain(found).collect())
    }
}

mod expansion;
#[cfg(test)]
mod tests;
mod text;
