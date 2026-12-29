//! Commands inside `$(...)`, `<(...)` and backticks.

use super::{parse, Parser, TooDeep};

/// Stands for what `mktemp` made: it is there, and nothing protected is in it.
pub const NEW_FOLDER: &str = "/tmp/$()";

/// `mktemp -d; echo .` prints more than the new folder.
fn only_mktemp(command: &str) -> bool {
    let more = [';', '|', '&', '\n', '<', '>', '$', '`'];
    command.split_whitespace().next() == Some("mktemp") && !command.trim().contains(more)
}

impl Parser<'_> {
    /// After an opening parenthesis: reads the commands up to the closing one.
    pub(super) fn substitution(&mut self) -> Result<(), TooDeep> {
        let end = closing(&self.text, self.at);
        let inner: String = self.text[self.at..end].iter().collect();
        self.at = (end + 1).min(self.text.len());
        self.nested(&inner)
    }

    pub(super) fn backticks(&mut self) -> Result<(), TooDeep> {
        let mut inner = String::new();
        while let Some(c) = self.take() {
            match c {
                '`' => break,
                '\\' => inner.extend(self.take()),
                c => inner.push(c),
            }
        }
        self.nested(&inner)
    }

    /// The output of the inner commands is unknown, so `$()` stands for it in the word. Only
    /// `$(pwd)` is as good as a variable, and `mktemp` makes something new.
    pub(super) fn nested(&mut self, inner: &str) -> Result<(), TooDeep> {
        let output = if inner.trim() == "pwd" {
            "${PWD}"
        } else if only_mktemp(inner) {
            NEW_FOLDER
        } else {
            "$()"
        };
        output.chars().for_each(|c| self.push(c));
        parse(inner, &self.now.dir, self.depth + 1, self.out)
    }
}

/// The word after `<<`, whether tabs before the end are skipped, and where the word ends.
fn delimiter(text: &[char], from: usize) -> (String, bool, usize) {
    let mut at = from;
    let indented = text.get(at) == Some(&'-');
    at += usize::from(indented);
    while matches!(text.get(at), Some(' ' | '\t')) {
        at += 1;
    }
    let mut word = String::new();
    while let Some(c) = text.get(at) {
        match c {
            '\'' | '"' | '\\' => {}
            ')' | ';' | '|' | '&' | '<' | '>' => break,
            c if c.is_whitespace() => break,
            c => word.push(*c),
        }
        at += 1;
    }
    (word, indented, at)
}

/// The line after the one that ends a here-document whose text starts at `from`.
fn after_here_doc(text: &[char], from: usize, end: &str, indented: bool) -> Option<usize> {
    let mut at = from;
    while at < text.len() {
        let rest = &text[at..];
        let length = rest.iter().position(|c| *c == '\n').unwrap_or(rest.len());
        let line: String = rest[..length].iter().collect();
        let line = if indented {
            line.trim_start_matches('\t')
        } else {
            line.as_str()
        };
        at += length;
        if line == end {
            // The new line itself is looked at again: another here-document may follow.
            return Some(at);
        }
        at += 1;
    }
    None
}

/// Where the parenthesis opened just before `from` closes, or the end of the text.
fn closing(text: &[char], from: usize) -> usize {
    let mut at = from;
    // What is open, innermost last: `(`, `'` or `"`. Quotes start afresh inside `$(`.
    let mut open = vec!['('];
    // The text of a here-document has no quotes and parentheses that count.
    let mut here_doc: Option<(String, bool)> = None;
    let mut endless = false;
    while at < text.len() {
        let inside = open.last().copied();
        match (inside, text[at]) {
            (Some('\''), '\'') | (Some('"'), '"') => {
                open.pop();
            }
            (Some('\''), _) => {}
            (Some('('), '\n') => {
                if let Some((end, indented)) = here_doc.take() {
                    match after_here_doc(text, at + 1, &end, indented) {
                        Some(next) => at = next - 1,
                        None => endless = true,
                    }
                }
            }
            (Some('('), '<') if text[at..].starts_with(&['<', '<', '<']) => at += 2,
            // One search to the end of the text is enough: a missing end stays missing.
            (Some('('), '<') if !endless && text.get(at + 1) == Some(&'<') => {
                let (end, indented, next) = delimiter(text, at + 2);
                here_doc = Some((end, indented));
                at = next - 1;
            }
            (_, '\\') => at += 1,
            (Some('"'), '$') if text.get(at + 1) == Some(&'(') => {
                open.push('(');
                at += 1;
            }
            (Some('"'), _) => {}
            (_, c @ ('\'' | '"' | '(')) => open.push(c),
            (_, ')') => {
                open.pop();
                if open.is_empty() {
                    return at;
                }
            }
            _ => {}
        }
        at += 1;
    }
    text.len()
}
