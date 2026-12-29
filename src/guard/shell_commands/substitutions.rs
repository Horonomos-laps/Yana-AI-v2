//! Commands inside `$(...)`, `<(...)` and backticks.

use super::{parse, Parser, TooDeep};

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
    /// `$(pwd)` is as good as a variable.
    pub(super) fn nested(&mut self, inner: &str) -> Result<(), TooDeep> {
        let output = if inner.trim() == "pwd" {
            "${PWD}"
        } else {
            "$()"
        };
        output.chars().for_each(|c| self.push(c));
        parse(inner, &self.now.dir, self.depth + 1, self.out)
    }
}

/// Where the parenthesis opened just before `from` closes, or the end of the text.
fn closing(text: &[char], from: usize) -> usize {
    let mut at = from;
    // What is open, innermost last: `(`, `'` or `"`. Quotes start afresh inside `$(`.
    let mut open = vec!['('];
    while at < text.len() {
        let inside = open.last().copied();
        match (inside, text[at]) {
            (Some('\''), '\'') | (Some('"'), '"') => {
                open.pop();
            }
            (Some('\''), _) => {}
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
