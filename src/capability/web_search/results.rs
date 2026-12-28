//! The service's answer as a short numbered list.

use crate::capability::error::CapabilityError;
use crate::capability::untrusted::is_invisible_format_char;
use serde_json::Value;

const MAX_TITLE_CHARS: usize = 200;
const MAX_URL_CHARS: usize = 500;
const MAX_SNIPPET_CHARS: usize = 500;

/// At most `limit` results. One without a usable link is left out.
pub(super) fn render(body: &[u8], limit: usize) -> Result<String, CapabilityError> {
    let external = |detail: String| CapabilityError::External { detail };
    let value: Value = serde_json::from_slice(body)
        .map_err(|error| external(format!("the search backend sent invalid JSON: {error}")))?;
    let results = value
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| external("the search backend's answer has no \"results\" list".into()))?;
    let entries: Vec<String> = results
        .iter()
        .filter_map(|item| usable_link(item).map(|link| (item, link)))
        .take(limit)
        .enumerate()
        .map(|(index, (item, link))| {
            let title = one_line(item, "title", MAX_TITLE_CHARS);
            let snippet = one_line(item, "content", MAX_SNIPPET_CHARS);
            format!("{}. {title}\n   {link}\n   {snippet}", index + 1)
        })
        .collect();
    if entries.is_empty() {
        return Ok("(no results)".to_string());
    }
    Ok(entries.join("\n"))
}

/// The link exactly as sent, or nothing: a shortened or cleaned one would be a different link
/// that looks valid.
fn usable_link(item: &Value) -> Option<&str> {
    let link = item.get("url")?.as_str()?;
    let plain = |c: char| !c.is_whitespace() && !c.is_control() && !is_invisible_format_char(c);
    let web = |url: url::Url| matches!(url.scheme(), "http" | "https");
    let usable = link.chars().count() <= MAX_URL_CHARS
        && link.chars().all(plain)
        && url::Url::parse(link).is_ok_and(web);
    usable.then_some(link)
}

fn one_line(item: &Value, name: &str, max: usize) -> String {
    let raw = item.get(name).and_then(Value::as_str).unwrap_or("");
    let spaced: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words: Vec<&str> = spaced.split_whitespace().collect();
    words.join(" ").chars().take(max).collect()
}
