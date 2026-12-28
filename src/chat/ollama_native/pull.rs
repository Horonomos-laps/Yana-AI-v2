//! The progress of a download: one JSON object per line.

use super::NAME;
use crate::capability::untrusted::printable;
use crate::chat::failure::cut_off;
use crate::chat::stream::Lines;
use anyhow::{bail, Result};
use serde_json::Value;
use std::io::Read;

/// All progress lines together. Hours of them fit; an endless stream does not.
const MAX_PROGRESS_BYTES: usize = 1024 * 1024 * 1024;
const MAX_SHOWN_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullEvent {
    Status(String),
    Progress { status: String, percent: u8 },
    Done,
    Error(String),
}

/// Reads until the download is whole. Every other end is an error.
pub(super) fn follow(reader: impl Read, mut on_event: impl FnMut(PullEvent)) -> Result<()> {
    let mut lines = Lines::new(NAME, reader, MAX_PROGRESS_BYTES);
    while let Some(line) = lines.next()? {
        // A line that says nothing this program knows is skipped; only "success" counts as one.
        let Some(event) = parse_line(&line) else {
            continue;
        };
        on_event(event.clone());
        match event {
            PullEvent::Done => return Ok(()),
            PullEvent::Error(message) => bail!("pull failed: {message}"),
            PullEvent::Status(_) | PullEvent::Progress { .. } => {}
        }
    }
    Err(cut_off(NAME))
}

fn parse_line(line: &str) -> Option<PullEvent> {
    let value: Value = serde_json::from_str(line).ok()?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Some(PullEvent::Error(shown(error)));
    }
    let status = value.get("status").and_then(Value::as_str)?;
    if status == "success" {
        return Some(PullEvent::Done);
    }
    let number = |field: &str| value.get(field).and_then(Value::as_u64);
    let status = shown(status);
    match (number("completed"), number("total")) {
        (Some(completed), Some(total)) if total > 0 => {
            let percent = completed as f64 / total as f64 * 100.0;
            Some(PullEvent::Progress {
                status,
                percent: percent.round().min(100.0) as u8,
            })
        }
        _ => Some(PullEvent::Status(status)),
    }
}

/// The server's own words, which are shown to a person. No key is ever sent to this server.
fn shown(text: &str) -> String {
    printable(text)
        .replace('\n', " ")
        .chars()
        .take(MAX_SHOWN_CHARS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(text: &str) -> PullEvent {
        PullEvent::Status(text.to_string())
    }

    #[test]
    fn parses_pull_progress_and_terminal_events() {
        let parse = |line: &str| parse_line(line).unwrap();
        assert_eq!(
            parse(r#"{"status":"pulling manifest"}"#),
            status("pulling manifest")
        );
        let progress = |percent| PullEvent::Progress {
            status: "downloading".to_string(),
            percent,
        };
        let line = r#"{"status":"downloading","completed":50,"total":200}"#;
        assert_eq!(parse(line), progress(25));
        let line = r#"{"status":"downloading","completed":900,"total":200}"#;
        assert_eq!(parse(line), progress(100), "never over 100");
        assert_eq!(parse(r#"{"status":"success"}"#), PullEvent::Done);
        assert_eq!(
            parse(r#"{"error":"model\u001b[2J not found"}"#),
            PullEvent::Error("model?[2J not found".to_string())
        );
        assert!(parse_line("not json at all").is_none());
    }

    #[test]
    fn zero_total_falls_back_to_status_not_a_division_by_zero() {
        let line = r#"{"status":"verifying digest","completed":0,"total":0}"#;
        assert_eq!(parse_line(line), Some(status("verifying digest")));
    }

    #[test]
    fn only_success_is_a_whole_download() {
        let mut events = Vec::new();
        let whole = "{\"status\":\"a\"}\n\nnoise\n{\"status\":\"success\"}\n{\"status\":\"b\"}\n";
        follow(whole.as_bytes(), |event| events.push(event)).unwrap();
        assert_eq!(events, [status("a"), PullEvent::Done]);
        for cut in ["", "{\"status\":\"a\"}\n", "{\"status\":\"succ"] {
            let error = follow(cut.as_bytes(), |_| {}).unwrap_err();
            assert!(error.to_string().contains("before it was complete"));
        }
        let failed = "{\"error\":\"no such model\"}\n{\"status\":\"success\"}\n";
        let error = follow(failed.as_bytes(), |_| {}).unwrap_err();
        assert_eq!(error.to_string(), "pull failed: no such model");
    }
}
