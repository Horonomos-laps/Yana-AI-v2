//! Collects possible paths from shell words whose quotes have been removed.

use std::collections::{BTreeSet, HashMap};
use text::{modified, name, range, require, text_payload, tilde, too_long};

const READINGS: usize = 256;
const VALUES: usize = 64;
const LENGTH: usize = 4096;
const DEPTH: usize = 8;
const WORK: usize = 8 * 1024 * 1024;
const DECLARATIONS: [&str; 5] = ["export", "declare", "local", "readonly", "typeset"];

/// More readings of one word than the guard follows. The caller must refuse.
#[derive(Debug, PartialEq, Eq)]
pub struct TooMany;

type Spellings = BTreeSet<String>;
type Readings = Result<Spellings, TooMany>;
type Lookup = dyn Fn(&str) -> Option<String>;

pub struct Variables {
    lookup: Box<Lookup>,
    assigned: HashMap<String, Spellings>,
}

impl Variables {
    /// `lookup` gives a variable of the environment the hook runs in.
    pub fn new(lookup: impl Fn(&str) -> Option<String> + 'static) -> Self {
        Self {
            lookup: Box::new(lookup),
            assigned: HashMap::new(),
        }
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
        let values = self.assigned.entry(var.to_owned()).or_default();
        let env = (self.lookup)(var).filter(|v| v != value && !values.contains(v));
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

struct Expansion<'a> {
    vars: &'a Variables,
    work: usize,
    /// The values being read, outermost first: `PATH=a:$PATH` must not go round in circles.
    open: Vec<(String, String)>,
}

impl<'a> Expansion<'a> {
    fn new(vars: &'a Variables) -> Self {
        Self {
            vars,
            work: WORK,
            open: Vec::new(),
        }
    }

    fn spend(&mut self, amount: usize) -> Result<(), TooMany> {
        self.work = self.work.checked_sub(amount).ok_or(TooMany)?;
        Ok(())
    }

    fn values(&mut self, var: &str, depth: usize) -> Readings {
        require(depth <= DEPTH)?;
        let env = (self.vars.lookup)(var);
        let assigned = self.vars.assigned.get(var);
        let mut out = Spellings::new();
        for raw in assigned.into_iter().flatten().chain(env.iter()) {
            let this = (var.to_owned(), raw.clone());
            if self.open.contains(&this) {
                continue;
            }
            self.open.push(this);
            let readings = self.word(raw, depth);
            self.open.pop();
            out.extend(readings?);
            require(out.len() <= VALUES)?;
        }
        Ok(out)
    }

    fn word(&mut self, word: &str, depth: usize) -> Readings {
        require(!too_long(word))?;
        self.spend(word.len() + 1)?;
        let mut out = one("");
        let (mut from, mut skip) = (0, 0);
        for (at, marker) in word.match_indices(['$', '{', '~', '\\']) {
            if at < skip {
                continue;
            }
            let tail = &word[at + 1..];
            let (end, options) = match (marker, tail.as_bytes().first()) {
                ("\\", _) => {
                    skip = at + 2;
                    continue;
                }
                ("$", Some(b'(' | b'{')) | ("{", _) => {
                    let open = at + usize::from(marker == "$");
                    let Some((count, parts)) = group(&word[open..], marker == "{")? else {
                        continue;
                    };
                    let end = open + count;
                    if marker == "$" && tail.starts_with('(') {
                        skip = end;
                        continue;
                    }
                    let options = if marker == "{" {
                        self.braces(&parts, depth)?
                    } else {
                        self.parameter(parts[0], &word[at..end], depth)?
                    };
                    if options.is_empty() {
                        continue;
                    }
                    (end, options)
                }
                ("$" | "~", _) => {
                    let var = if marker == "$" { name(tail) } else { "HOME" };
                    if var.is_empty() || (marker == "~" && !tilde(tail, &word[..at])) {
                        continue;
                    }
                    let end = at + 1 + if marker == "$" { var.len() } else { 0 };
                    (end, self.parameter(var, &word[at..end], depth)?)
                }
                _ => continue,
            };
            out = self.join(out, &one(&word[from..at]))?;
            out = self.join(out, &options)?;
            (from, skip) = (end, end);
        }
        self.join(out, &one(&word[from..]))
    }

    fn parameter(&mut self, body: &str, raw: &str, depth: usize) -> Readings {
        let var = name(body);
        if var.is_empty() {
            return Ok(one(raw));
        }
        let tail = &body[var.len()..];
        let mut out = self.values(var, depth + 1)?;
        if out.is_empty() {
            out.extend([raw.to_owned(), String::new()]);
        }
        let op = tail.strip_prefix(':').unwrap_or(tail);
        match op.as_bytes().first() {
            Some(b'-' | b'=' | b'+') => out.extend(self.word(&op[1..], depth)?),
            Some(b'#' | b'%' | b'/') => {
                let altered: Vec<_> = out.iter().filter_map(|value| modified(value, op)).collect();
                out.extend(altered);
            }
            Some(_) => return Ok(one(raw)),
            None => {}
        }
        Ok(out)
    }

    fn braces(&mut self, parts: &[&str], depth: usize) -> Readings {
        if parts.len() == 1 {
            return Ok(range(parts[0]).unwrap_or_default());
        }
        let mut out = Spellings::new();
        for part in parts {
            out.extend(self.word(part, depth)?);
            require(out.len() <= READINGS)?;
        }
        Ok(out)
    }

    fn join(&mut self, left: Spellings, right: &Spellings) -> Readings {
        let mut out = Spellings::new();
        for a in left {
            for b in right {
                self.spend(a.len() + b.len() + 1)?;
                let value = format!("{a}{b}");
                require(!too_long(&value))?;
                out.insert(value);
                require(out.len() <= READINGS)?;
            }
        }
        Ok(out)
    }
}

type Group<'a> = (usize, Vec<&'a str>);
/// Commas in nested groups belong to the inner expansion.
fn group(word: &str, commas: bool) -> Result<Option<Group<'_>>, TooMany> {
    let mut stack = vec![if word.starts_with('(') { ')' } else { '}' }];
    let mut parts = Vec::new();
    let mut start = 1;
    let mut chars = word.char_indices().skip(1);
    while let Some((at, c)) = chars.next() {
        let close = stack.last().copied();
        match c {
            '\\' => {
                chars.next();
            }
            '(' if close == Some(')') || word[..at].ends_with('$') => stack.push(')'),
            '{' if close == Some('}') => stack.push('}'),
            c if Some(c) == close => {
                stack.pop();
                if stack.is_empty() {
                    parts.push(&word[start..at]);
                    return Ok(Some((at + 1, parts)));
                }
            }
            ',' if commas && stack.len() == 1 => {
                parts.push(&word[start..at]);
                start = at + 1;
            }
            _ => {}
        }
        require(stack.len() <= 32)?;
    }
    Ok(None)
}

fn one(text: &str) -> Spellings {
    [text.to_owned()].into()
}

#[cfg(test)]
mod tests;
mod text;
