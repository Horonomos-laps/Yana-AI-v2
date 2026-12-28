//! What the person sees. Answers and questions go to `out`, everything about them to `notes`.

use serde_json::Value;
use std::io::{self, Write};
use yana_guard::chat::visible::{for_terminal, visible};
use yana_guard::runtime::RuntimeEvent;

const MAX_NOTE_CHARS: usize = 200;

pub(super) struct Screen<O, E> {
    out: O,
    notes: E,
    /// Text without a line break at its end was written last.
    in_line: bool,
    failed: Option<io::Error>,
}

impl<O: Write, E: Write> Screen<O, E> {
    pub fn new(out: O, notes: E) -> Self {
        Self {
            out,
            notes,
            in_line: false,
            failed: None,
        }
    }

    pub fn show(&mut self, event: &RuntimeEvent) {
        match event {
            RuntimeEvent::TextDelta(text) => self.text(&for_terminal(text)),
            RuntimeEvent::ToolRequested(call) => {
                self.short_note(&format!("{} {}", call.name, call.arguments_json));
            }
            RuntimeEvent::ToolCompleted(result) if result.denied => {
                self.short_note(&format!("refused: {}", result.output));
            }
            RuntimeEvent::ToolCompleted(result) if result.is_error => {
                self.short_note(&format!("failed: {}", result.output));
            }
            RuntimeEvent::ToolCompleted(_) => self.note("done"),
            RuntimeEvent::Diagnostic { message } => self.note(message),
            // The others say nothing new to a person, and an error is reported by the turn.
            _ => {}
        }
    }

    /// The whole preview, so that nothing in it can be left out without anyone knowing.
    pub fn question(&mut self, tool: &str, preview: &Value) {
        self.end_line();
        let mut text = format!("\nYana asks to use {}:\n", visible(tool));
        for (name, value) in preview.as_object().into_iter().flatten() {
            // These tie the answer to the call and tell a person nothing.
            if name.ends_with("_sha256") || name == "truncated" {
                continue;
            }
            match value {
                Value::Array(items) => {
                    text.push_str(&format!("  {}:\n", visible(name)));
                    for item in items {
                        text.push_str(&format!("    {}\n", plain(item)));
                    }
                }
                value => text.push_str(&format!("  {}: {}\n", visible(name), plain(value))),
            }
        }
        self.text(&text);
    }

    /// One line, with the start only of what a model wrote.
    fn short_note(&mut self, text: &str) {
        let mut start: String = text.chars().take(MAX_NOTE_CHARS).collect();
        if start.len() < text.len() {
            start.push('…');
        }
        self.note(&start);
    }

    pub fn note(&mut self, text: &str) {
        self.end_line();
        let written = writeln!(self.notes, "· {}", visible(text));
        self.keep(written);
    }

    pub fn end_line(&mut self) {
        if self.in_line {
            self.text("\n");
        }
    }

    /// Whether all of it could be written.
    pub fn check(&mut self) -> io::Result<()> {
        self.failed.take().map_or(Ok(()), Err)
    }

    /// Already safe for a terminal.
    fn text(&mut self, text: &str) {
        if let Some(last) = text.chars().last() {
            self.in_line = last != '\n';
        }
        let written = self
            .out
            .write_all(text.as_bytes())
            .and_then(|()| self.out.flush());
        self.keep(written);
    }

    fn keep(&mut self, written: io::Result<()>) {
        if let Err(error) = written {
            self.failed.get_or_insert(error);
        }
    }
}

/// The preview has spelled out unseen characters already. It is done again, for a preview that
/// may one day forget it, but a tab stays: in a changed line it is indentation.
fn plain(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let parts: Vec<String> = text.split('\t').map(visible).collect();
    parts.join("\t")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use yana_guard::model::tool::ToolCall;

    fn shown(act: impl FnOnce(&mut Screen<&mut Vec<u8>, &mut Vec<u8>>)) -> (String, String) {
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        let mut screen = Screen::new(&mut out, &mut notes);
        act(&mut screen);
        screen.check().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (text(out), text(notes))
    }

    #[test]
    fn a_question_shows_every_part_of_the_preview() {
        let preview = json!({
            "kind": "command", "command": "ls 'a b'", "argv": ["ls", "a b"],
            "lines": ["+ \tx", "- y"], "additions": 1, "new field": {"a": 1},
            "truncated": false, "arguments_sha256": "00",
        });
        let (out, _) = shown(|screen| screen.question("run_command", &preview));
        let expected = "\nYana asks to use run_command:\n  kind: command\n  command: ls 'a b'\n  \
             argv:\n    ls\n    a b\n  lines:\n    + \tx\n    - y\n  additions: 1\n  \
             new field: {\"a\":1}\n";
        assert_eq!(out, expected);
    }

    #[test]
    fn nothing_from_a_model_reaches_the_terminal_as_it_is() {
        let (out, notes) = shown(|screen| {
            screen.show(&RuntimeEvent::TextDelta("a\u{1b}[2J".to_string()));
            screen.show(&RuntimeEvent::ToolRequested(ToolCall {
                id: "1".to_string(),
                name: "read\u{1b}c".to_string(),
                arguments_json: format!("{{\"path\":\"{}\u{202e}\"}}\r\n", "x".repeat(300)),
            }));
            screen.show(&RuntimeEvent::Diagnostic {
                message: "b\u{7}".to_string(),
            });
            screen.question("t\u{1b}", &json!({"k\u{1b}": "v\u{1b}", "l": ["\u{1b}"]}));
        });
        for text in [&out, &notes] {
            assert!(
                !text.chars().any(|c| c.is_control() && c != '\n'),
                "{text:?}"
            );
        }
        assert!(out.starts_with("a?[2J\n"), "a note starts on its own line");
        assert_eq!(notes.lines().count(), 2);
        assert!(notes.lines().next().unwrap().chars().count() < 230);
    }

    #[test]
    fn a_question_that_could_not_be_written_is_noticed() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut screen = Screen::new(Closed, Vec::new());
        screen.question("run_command", &json!({"command": "ls"}));
        assert!(screen.check().is_err());
    }
}
