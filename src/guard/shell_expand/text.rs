//! Small readings of a piece of text, without any variable.

use super::{Spellings, TooMany, LENGTH, VALUES};

pub(super) fn name(word: &str) -> &str {
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        return "";
    }
    let invalid = |c: char| !c.is_ascii_alphanumeric() && c != '_';
    word.split(invalid).next().unwrap_or_default()
}

/// Keeps the unmodified value alongside literal trims and substitutions.
pub(super) fn modified(value: &str, op: &str) -> Option<String> {
    if let Some(prefix) = op.strip_prefix("##").or_else(|| op.strip_prefix('#')) {
        return value.strip_prefix(prefix).map(str::to_owned);
    }
    if let Some(suffix) = op.strip_prefix("%%").or_else(|| op.strip_prefix('%')) {
        return value.strip_suffix(suffix).map(str::to_owned);
    }
    let (from, to) = op.strip_prefix('/')?.split_once('/')?;
    (!from.is_empty()).then(|| value.replacen(from, to, 1))
}

/// Wide numeric ranges stay literal so loop counters do not exhaust the path budget.
pub(super) fn range(body: &str) -> Option<Spellings> {
    let (first, last) = body.split_once("..")?;
    if let ([a], [b]) = (first.as_bytes(), last.as_bytes()) {
        if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() {
            let letters = *a.min(b)..=*a.max(b);
            return Some(letters.map(|c| char::from(c).to_string()).collect());
        }
    }
    let (a, b) = (first.parse::<i64>().ok()?, last.parse::<i64>().ok()?);
    (a.abs_diff(b) < VALUES as u64).then(|| (a.min(b)..=a.max(b)).map(|n| n.to_string()).collect())
}

pub(super) fn require(within_limit: bool) -> Result<(), TooMany> {
    within_limit.then_some(()).ok_or(TooMany)
}

pub(super) fn tilde(tail: &str, prefix: &str) -> bool {
    (prefix.is_empty() || prefix.ends_with('=')) && (tail.is_empty() || tail.starts_with('/'))
}

pub(super) fn too_long(word: &str) -> bool {
    word.len() > LENGTH && word.chars().nth(LENGTH).is_some()
}

/// Long prose and JSON are opaque because they can contain lots of shell-like punctuation.
pub(super) fn text_payload(word: &str) -> bool {
    (too_long(word) && word.contains(char::is_whitespace))
        || (word.starts_with(['{', '['])
            && serde_json::from_str::<serde::de::IgnoredAny>(word).is_ok())
}
