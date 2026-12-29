//! Splits a shell command line into the simple commands it would run.
//!
//! `shell-words` only removes quotes: `a && b`, `x>file` and `$(b)` stay glued together, so a
//! guard that reads its result sees the first command and nothing else. This follows quotes,
//! separators, redirections, here-documents and substitutions. It does not expand variables or
//! globs, and it is lenient: text a shell would refuse still gives the commands found in it.

use ending::End;

pub use ending::cd_operand;
pub use substitutions::NEW_FOLDER;

/// One command: its words without quotes, the files its redirections write, and the folder
/// the `cd` commands before it lead to (empty when there were none).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Simple {
    pub words: Vec<String>,
    pub sinks: Vec<String>,
    pub dir: String,
    /// Does it read what the command before it prints?
    pub piped: bool,
    pub after: After,
    /// Does it surely run, exactly once, before the commands after it?
    pub sure: bool,
    /// Is it the name in front of a function body, `name() { ... }`?
    pub defines: bool,
}

/// When does a command run, seen from the one before it?
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum After {
    #[default]
    Any,
    /// Only when that one succeeded.
    Success,
    Other,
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

/// Does the line end inside a quote? Then the commands found in it are a guess. An apostrophe in
/// a here-document or a comment is only text.
pub fn ends_in_a_quote(command: &str) -> bool {
    let mut out = Vec::new();
    let mut parser = Parser::new(command, "", 0, &mut out);
    parser.run().is_ok() && parser.open_quote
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
    /// For `popd` and `cd -`.
    pushed: Vec<String>,
    last_dir: String,
    /// How many `if`, loops and function bodies are open.
    blocks: usize,
    open_quote: bool,
    here_docs: Vec<(String, bool)>,
    /// Here-documents whose end was looked for and is not in the text.
    endless: Vec<(String, bool)>,
    out: &'a mut Vec<Simple>,
}

fn parse(text: &str, dir: &str, depth: usize, out: &mut Vec<Simple>) -> Result<(), TooDeep> {
    if depth > MAX_DEPTH {
        return Err(TooDeep);
    }
    Parser::new(text, dir, depth, out).run()
}

impl<'a> Parser<'a> {
    fn new(text: &str, dir: &str, depth: usize, out: &'a mut Vec<Simple>) -> Self {
        Self {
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
            pushed: Vec::new(),
            last_dir: dir.to_string(),
            blocks: 0,
            open_quote: false,
            here_docs: Vec::new(),
            endless: Vec::new(),
            out,
        }
    }

    fn run(&mut self) -> Result<(), TooDeep> {
        while let Some(c) = self.take() {
            match c {
                '\\' => match self.take() {
                    Some('\n') => {}
                    None => self.open_quote = true,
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
                    self.end_word();
                    if self.in_loop_head() {
                        continue;
                    }
                    let shell = self.end_command(End::Sequence)?;
                    self.skip_here_docs(shell)?;
                }
                c if c.is_whitespace() => self.end_word(),
                '&' if self.peek() == Some('>') => {
                    self.at += 1;
                    self.redirect_out()?;
                }
                '|' => {
                    let end = if self.take_if('|') {
                        End::Or
                    } else {
                        End::Pipe
                    };
                    self.take_if('&');
                    self.end_command(end)?;
                }
                '&' => {
                    let end = if self.take_if('&') {
                        End::And
                    } else {
                        End::Background
                    };
                    self.end_command(end)?;
                }
                ';' => {
                    self.end_command(End::Sequence)?;
                }
                '(' => {
                    self.end_word();
                    self.now.defines = self.at_a_function();
                    self.end_command(End::Sequence)?;
                    self.outer_dirs.push(self.now.dir.clone());
                }
                ')' => {
                    self.end_command(End::Sequence)?;
                    if let Some(dir) = self.outer_dirs.pop() {
                        self.now.dir = dir;
                    }
                }
                '>' => self.redirect_out()?,
                '<' => self.redirect_in()?,
                c => self.push(c),
            }
        }
        self.end_command(End::Sequence)?;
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
        self.open_quote = true;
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
        self.open_quote = true;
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
}

fn is_descriptor(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_digit())
}

mod ending;
mod redirects;
mod substitutions;
#[cfg(test)]
mod tests;
