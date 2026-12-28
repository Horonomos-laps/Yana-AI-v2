//! A long comparison made short: the changed lines and a little around them.

use super::super::visible::visible;

pub(super) const MAX_LINES: usize = 200;
pub(super) const MAX_LINE_CHARS: usize = 240;
/// Unchanged lines kept on each side of a changed one.
const CONTEXT: usize = 2;
/// Stands for unchanged lines that are left out.
const GAP: &str = "  …";
const REDACTED: &str = "[redacted — may reference a secret]";
const SECRET_MARKERS: [&str; 7] = [
    "SECRET",
    "TOKEN",
    "PASSWORD",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "BEARER",
];

#[derive(Default)]
pub(super) struct Compact {
    pub lines: Vec<String>,
    pub additions: usize,
    pub deletions: usize,
    /// Lines of the existing file that are hidden because they look like a secret.
    pub redacted: usize,
    /// Part of the change is not shown.
    pub truncated: bool,
}

/// `unified` has one line for each line of the file, after `"  "` (kept), `"- "` or `"+ "`. The
/// counts are for the whole change, also when not all of it is shown.
pub(super) fn compact(unified: &str) -> Compact {
    let all: Vec<&str> = unified.split_terminator('\n').collect();
    let count = |sign: &str| all.iter().filter(|line| line.starts_with(sign)).count();
    let mut out = Compact {
        additions: count("+ "),
        deletions: count("- "),
        ..Compact::default()
    };
    let mut next = 0;
    for index in near_a_change(&all) {
        let gap = index > next && !out.lines.is_empty();
        if out.lines.len() + usize::from(gap) >= MAX_LINES {
            out.truncated = true;
            break;
        }
        if gap {
            out.lines.push(GAP.to_string());
        }
        next = index + 1;
        out.show(all[index]);
    }
    out
}

fn near_a_change(all: &[&str]) -> Vec<usize> {
    let mut keep = vec![false; all.len()];
    for (index, line) in all.iter().enumerate() {
        if line.starts_with("+ ") || line.starts_with("- ") {
            let end = (index + CONTEXT + 1).min(all.len());
            keep[index.saturating_sub(CONTEXT)..end].fill(true);
        }
    }
    (0..all.len()).filter(|index| keep[*index]).collect()
}

impl Compact {
    fn show(&mut self, line: &str) {
        let (sign, body) = line.split_at_checked(2).unwrap_or(("", line));
        // An added line is what the person approves: hiding it would let any line pass unread by
        // naming a secret in it. The model wrote it, so it is no secret from the model.
        if sign != "+ " && looks_like_a_secret(body) {
            self.redacted += 1;
            self.lines.push(format!("{sign}{REDACTED}"));
            return;
        }
        // Indentation stays readable; a tab hides nothing.
        let parts: Vec<String> = body.split('\t').map(visible).collect();
        let text = parts.join("\t");
        let length = text.chars().count();
        if length <= MAX_LINE_CHARS {
            self.lines.push(format!("{sign}{text}"));
            return;
        }
        self.truncated = true;
        let start: String = text.chars().take(MAX_LINE_CHARS).collect();
        let rest = length - MAX_LINE_CHARS;
        self.lines
            .push(format!("{sign}{start}… ({rest} more characters)"));
    }
}

fn looks_like_a_secret(line: &str) -> bool {
    let upper = line.to_uppercase();
    SECRET_MARKERS.iter().any(|marker| upper.contains(marker))
}
