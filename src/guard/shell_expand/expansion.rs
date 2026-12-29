//! Reads one word with the variables known so far.

use super::text::{modified, name, range, require, tilde, too_long};
use super::{Spellings, TooMany, Variables, READINGS, VALUES};

type Readings = Result<Spellings, TooMany>;

const WORK: usize = 8 * 1024 * 1024;
const DEPTH: usize = 8;
pub(super) struct Expansion<'a> {
    vars: &'a Variables,
    work: usize,
    /// The values being read, outermost first: `PATH=a:$PATH` must not go round in circles.
    open: Vec<(String, String)>,
}

impl<'a> Expansion<'a> {
    pub(super) fn new(vars: &'a Variables) -> Self {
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

    pub(super) fn values(&mut self, var: &str, depth: usize) -> Readings {
        require(depth <= DEPTH)?;
        let env = self.vars.environment(var);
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

    pub(super) fn word(&mut self, word: &str, depth: usize) -> Readings {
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
                out = out.iter().map(|value| modified(value, op)).collect();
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

    pub(super) fn join(&mut self, left: Spellings, right: &Spellings) -> Readings {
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
