//! What the end of a command means for the ones after it: folders, blocks and nested scripts.

use super::super::shell_programs::{effective, is_shell, join, program, shell_script};
use super::{parse, After, Parser, Role, Simple, TooDeep};

/// What ended a command.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum End {
    /// `;`, a new line, a parenthesis or the end of the text.
    Sequence,
    /// `&&`
    And,
    /// `||`
    Or,
    Pipe,
    Background,
}

impl Parser<'_> {
    /// Stores the command read so far. True when it is a shell, which runs its here-document.
    pub(super) fn end_command(&mut self, end: End) -> Result<bool, TooDeep> {
        self.end_word();
        self.role = Role::Argument;
        let next = Simple {
            dir: self.now.dir.clone(),
            piped: end == End::Pipe,
            after: match end {
                End::Sequence | End::Background => After::Any,
                End::And => After::Success,
                End::Or | End::Pipe => After::Other,
            },
            ..Simple::default()
        };
        let mut done = std::mem::replace(&mut self.now, next);
        if done.words.is_empty() && done.sinks.is_empty() {
            // A line may end after `|` or `&&`, and a subshell may start there.
            if end == End::Sequence {
                self.now.piped = done.piped;
                self.now.after = done.after;
            }
            return Ok(false);
        }
        let blocks_before = self.blocks;
        self.count_blocks(&done.words);
        let starts_loop = done.words[..].first().is_some_and(|w| w == "for");
        let blocks = if starts_loop {
            blocks_before
        } else {
            self.blocks
        };
        done.sure = self.depth == 0
            && self.outer_dirs.is_empty()
            && blocks == 0
            && done.after == After::Any
            && matches!(end, End::Sequence | End::And | End::Or);
        self.follow(done)
    }

    fn follow(&mut self, done: Simple) -> Result<bool, TooDeep> {
        let dir = done.dir.clone();
        let words = effective(&done.words).to_vec();
        self.out.push(done);
        let Some((first, arguments)) = words.split_first() else {
            return Ok(false);
        };
        let head = program(first);
        let depth = self.depth + 1;
        match head.as_str() {
            "cd" | "pushd" | "popd" => {
                if head == "pushd" {
                    self.pushed.push(dir.clone());
                }
                let to = cd_operand(arguments);
                self.now.dir = match (head.as_str(), to) {
                    ("popd", _) => self.pushed.pop().unwrap_or_default(),
                    (_, "-") => self.last_dir.clone(),
                    (_, to) => join(&dir, to),
                };
                self.last_dir = dir;
            }
            "eval" => parse(&arguments.join(" "), &dir, depth, self.out)?,
            // It runs its first argument later.
            "trap" => {
                let script = arguments.first().map_or("", String::as_str);
                parse(script, &dir, depth, self.out)?;
            }
            _ if is_shell(&head) => {
                if let Some(script) = shell_script(arguments) {
                    parse(script, &dir, depth, self.out)?;
                }
            }
            _ => {}
        }
        Ok(is_shell(&head))
    }

    /// Inside `if`, a loop or a function nobody knows whether, or how often, a command runs.
    fn count_blocks(&mut self, words: &[String]) {
        let mut words = words.iter();
        while let Some(word) = words.next() {
            match word.as_str() {
                "if" | "while" | "until" | "for" | "case" | "select" | "{" => self.blocks += 1,
                "fi" | "done" | "esac" | "}" => self.blocks = self.blocks.saturating_sub(1),
                "function" => {
                    words.next();
                }
                "!" | "then" | "elif" | "else" | "do" => {}
                _ => break,
            }
        }
    }
}

/// Where `cd` goes: home without an argument, `-` for the folder before.
pub fn cd_operand(arguments: &[String]) -> &str {
    let operand = |w: &&String| *w == "-" || !w.starts_with('-');
    arguments.iter().find(operand).map_or("~", String::as_str)
}
