//! Splits a shell command line into the simple commands it would run.
//!
//! `shell-words` only removes quotes: `a && b`, `x>file` and `$(b)` stay glued together, so a
//! guard that reads its result sees the first command and nothing else. This follows quotes,
//! separators, redirections, here-documents and substitutions. It does not expand variables or
//! globs, and it is lenient: text a shell would refuse still gives the commands found in it.

use super::shell_programs::{effective, is_shell, join, program, shell_script};

/// One command: its words without quotes, the files its redirections write, and the folder
/// the `cd` commands before it lead to (empty when there were none).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Simple {
    pub words: Vec<String>,
    pub sinks: Vec<String>,
    pub dir: String,
    /// Does it read what the command before it prints?
    pub piped: bool,
}

/// Commands nested deeper than the guard follows. The caller must refuse.
#[derive(Debug, PartialEq)]
pub struct TooDeep;

const MAX_DEPTH: usize = 16;

pub fn simple_commands(command: &str) -> Result<Vec<Simple>, TooDeep> {
    let mut out = Vec::new();
    parse(command, "", 0, &mut out)?;
    Ok(out)
}

/// What the word being read is for.
#[derive(Default, Clone, Copy, PartialEq)]
enum Role {
    #[default]
    Argument,
    Sink,
    /// `>&word`: a file, unless it is a descriptor number or `-`.
    SinkOrDescriptor,
    Input,
    HereDoc,
}

struct Parser<'a> {
    text: Vec<char>,
    at: usize,
    depth: usize,
    word: Option<String>,
    role: Role,
    now: Simple,
    outer_dirs: Vec<String>,
    here_docs: Vec<(String, bool)>,
    out: &'a mut Vec<Simple>,
}

fn parse(text: &str, dir: &str, depth: usize, out: &mut Vec<Simple>) -> Result<(), TooDeep> {
    if depth > MAX_DEPTH {
        return Err(TooDeep);
    }
    let mut parser = Parser {
        text: text.chars().collect(),
        at: 0,
        depth,
        word: None,
        role: Role::default(),
        now: Simple {
            dir: dir.to_string(),
            ..Simple::default()
        },
        outer_dirs: Vec::new(),
        here_docs: Vec::new(),
        out,
    };
    parser.run()
}

impl Parser<'_> {
    fn run(&mut self) -> Result<(), TooDeep> {
        while let Some(c) = self.take() {
            match c {
                '\\' => match self.take() {
                    Some('\n') | None => {}
                    Some(next) => self.push(next),
                },
                '\'' => self.single_quoted(false),
                '"' => self.double_quoted()?,
                '`' => self.backticks()?,
                '$' => self.dollar()?,
                '#' if self.word.is_none() => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '\n' => {
                    let shell = self.end_command()?;
                    self.skip_here_docs(shell)?;
                }
                c if c.is_whitespace() => self.end_word(),
                '&' if self.peek() == Some('>') => {
                    self.at += 1;
                    self.redirect_out()?;
                }
                '|' => {
                    self.end_command()?;
                    self.now.piped = !self.take_if('|');
                    self.take_if('&');
                }
                ';' | '&' => {
                    self.end_command()?;
                }
                '(' => {
                    self.end_command()?;
                    self.outer_dirs.push(self.now.dir.clone());
                }
                ')' => {
                    self.end_command()?;
                    if let Some(dir) = self.outer_dirs.pop() {
                        self.now.dir = dir;
                    }
                }
                '>' => self.redirect_out()?,
                '<' => self.redirect_in()?,
                c => self.push(c),
            }
        }
        self.end_command()?;
        Ok(())
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn take(&mut self) -> Option<char> {
        let c = self.peek();
        self.at += usize::from(c.is_some());
        c
    }

    fn take_if(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        self.at += usize::from(found);
        found
    }

    fn push(&mut self, c: char) {
        self.word.get_or_insert_with(String::new).push(c);
    }

    /// `escapes` for `$'...'`, where a backslash hides the next character.
    fn single_quoted(&mut self, escapes: bool) {
        self.word.get_or_insert_with(String::new);
        while let Some(c) = self.take() {
            match c {
                '\'' => return,
                '\\' if escapes => {
                    if let Some(next) = self.take() {
                        self.push(next);
                    }
                }
                c => self.push(c),
            }
        }
    }

    fn double_quoted(&mut self) -> Result<(), TooDeep> {
        self.word.get_or_insert_with(String::new);
        while let Some(c) = self.take() {
            match c {
                '"' => return Ok(()),
                '\\' => match self.take() {
                    Some('\n') | None => {}
                    Some(next) if matches!(next, '$' | '`' | '"' | '\\') => self.push(next),
                    Some(next) => {
                        self.push('\\');
                        self.push(next);
                    }
                },
                '`' => self.backticks()?,
                '$' if self.peek() == Some('(') => self.dollar()?,
                c => self.push(c),
            }
        }
        Ok(())
    }

    fn dollar(&mut self) -> Result<(), TooDeep> {
        if self.take_if('(') {
            return self.substitution();
        }
        if self.take_if('\'') {
            self.single_quoted(true);
        } else if self.peek() != Some('"') {
            self.push('$');
        }
        Ok(())
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else {
            return;
        };
        match std::mem::take(&mut self.role) {
            Role::Argument => self.now.words.push(word),
            Role::Sink => self.now.sinks.push(word),
            Role::SinkOrDescriptor if word == "-" || is_descriptor(&word) => {}
            Role::SinkOrDescriptor => self.now.sinks.push(word),
            Role::Input => {}
            Role::HereDoc => {
                if let Some(last) = self.here_docs.last_mut() {
                    last.0 = word;
                }
            }
        }
    }

    /// Stores the command read so far. True when it is a shell, which runs its here-document.
    fn end_command(&mut self) -> Result<bool, TooDeep> {
        self.end_word();
        self.role = Role::Argument;
        let next = Simple {
            dir: self.now.dir.clone(),
            ..Simple::default()
        };
        let done = std::mem::replace(&mut self.now, next);
        if done.words.is_empty() && done.sinks.is_empty() {
            // A line may end after `|`, and a subshell may start there.
            self.now.piped = done.piped;
            return Ok(false);
        }
        let dir = done.dir.clone();
        let words = effective(&done.words).to_vec();
        self.out.push(done);
        let Some((first, arguments)) = words.split_first() else {
            return Ok(false);
        };
        let head = program(first);
        let depth = self.depth + 1;
        if head == "cd" || head == "pushd" {
            if let Some(to) = arguments.iter().find(|w| !w.starts_with('-')) {
                self.now.dir = join(&dir, to);
            }
        } else if head == "eval" {
            parse(&arguments.join(" "), &dir, depth, self.out)?;
        } else if head == "trap" {
            // It runs its first argument later.
            parse(
                arguments.first().map_or("", String::as_str),
                &dir,
                depth,
                self.out,
            )?;
        } else if is_shell(&head) {
            if let Some(script) = shell_script(arguments) {
                parse(script, &dir, depth, self.out)?;
            }
        }
        Ok(is_shell(&head))
    }
}

fn is_descriptor(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_digit())
}

mod redirects;
mod substitutions;
#[cfg(test)]
mod tests;
