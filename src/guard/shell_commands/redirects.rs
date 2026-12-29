//! Redirections and here-documents.

use super::{is_descriptor, parse, Parser, Role, TooDeep};

const MAX_ENDLESS: usize = 32;

impl Parser<'_> {
    /// After `>`: also `>>`, `>|`, `>&`, `2>` and `>(command)`.
    pub(super) fn redirect_out(&mut self) -> Result<(), TooDeep> {
        if self.role == Role::Argument && self.word.as_deref().is_some_and(is_descriptor) {
            self.word = None;
        }
        self.end_word();
        if self.take_if('(') {
            return self.substitution();
        }
        self.role = Role::Sink;
        if !self.take_if('>') && !self.take_if('|') && self.take_if('&') {
            self.role = Role::SinkOrDescriptor;
        }
        Ok(())
    }

    /// After `<`: also `<<word`, `<<<word`, `<>file` and `<(command)`.
    pub(super) fn redirect_in(&mut self) -> Result<(), TooDeep> {
        if self.role == Role::Argument && self.word.as_deref().is_some_and(is_descriptor) {
            self.word = None;
        }
        self.end_word();
        if self.take_if('(') {
            return self.substitution();
        }
        self.role = Role::Input;
        if self.take_if('>') {
            self.role = Role::Sink;
        } else if self.take_if('<') {
            if !self.take_if('<') {
                self.role = Role::HereDoc;
                let indented = self.take_if('-');
                self.here_docs.push((String::new(), indented));
            }
        } else {
            self.take_if('&');
        }
        Ok(())
    }

    pub(super) fn skip_here_docs(&mut self, run_by_shell: bool) -> Result<(), TooDeep> {
        for (end, indented) in std::mem::take(&mut self.here_docs) {
            // Each search reads the rest of the text, so the same one is not made twice.
            if self.endless.contains(&(end.clone(), indented)) {
                continue;
            }
            let start = self.at;
            let mut ended = false;
            let mut body = String::new();
            while self.at < self.text.len() {
                let rest = &self.text[self.at..];
                let length = rest.iter().position(|c| *c == '\n').unwrap_or(rest.len());
                let mut line: String = rest[..length].iter().collect();
                self.at = (self.at + length + 1).min(self.text.len());
                if indented {
                    line = line.trim_start_matches('\t').to_string();
                }
                if line == end {
                    ended = true;
                    break;
                }
                body.push_str(&line);
                body.push('\n');
            }
            if !ended {
                // Not a here-document after all (`((1<<2))`): what follows are commands.
                self.at = start;
                self.endless.push((end, indented));
                if self.endless.len() > MAX_ENDLESS {
                    return Err(TooDeep);
                }
            } else if run_by_shell {
                parse(&body, &self.now.dir, self.depth + 1, self.out)?;
            }
        }
        Ok(())
    }
}
