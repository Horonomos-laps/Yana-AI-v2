//! What a person is shown before they approve a tool call, as JSON for any client.
//!
//! The arguments are read by the same functions as for the call itself. A call that cannot work,
//! or cannot be shown, gives `{"error": ..}`. Nothing is changed and nothing is sent; whether
//! the call may run is decided elsewhere.
//!
//! What would be written or run is shown as it is, with unseen characters spelled out. Where
//! something had to be left out, `truncated` is true: such a preview is not the whole change.

mod compact;

use super::tools::{run_command, web_search, write_file};
use super::visible::visible;
use crate::capability::config_write::propose_config_write;
use crate::capability::error::CapabilityError;
use crate::capability::file_mutation::{propose_file_write, FileMutationDiff};
use crate::capability::file_patch::{parse_patch_call, propose_file_patch};
use crate::capability::patch::{EditReport, MatchLevel};
use crate::capability::web_search::disclose;
use crate::evidence::signing::sha256_hex;
use serde_json::{json, Value};
use std::path::Path;

/// `None` for a tool that needs no approval, and for an unknown one.
///
/// The same call in the same project gives the same value, and any other call gives another one:
/// an approval can be tied to it. A value with `error` must never be approved.
pub fn for_call(root: &Path, tool: &str, arguments_json: &str) -> Option<Value> {
    let preview = match tool {
        "run_command" => command(arguments_json),
        "write_file" => write(root, arguments_json, propose_file_write),
        "write_config" => write(root, arguments_json, propose_config_write),
        "patch_file" => patch(root, arguments_json),
        "web_search" => search(root, arguments_json),
        _ => return None,
    };
    // An error can repeat a path that the model chose.
    let mut preview = preview.unwrap_or_else(|error| json!({"error": visible(&error)}));
    // Two different calls can look the same once unseen characters are spelled out.
    preview["arguments_sha256"] = sha256_hex(arguments_json.as_bytes()).into();
    Some(preview)
}

fn command(arguments_json: &str) -> Result<Value, String> {
    let prepared = run_command::prepare_call(arguments_json)?;
    let argv: Vec<String> = prepared.argv().iter().map(|part| visible(part)).collect();
    Ok(json!({"kind": "command", "command": prepared.shown(), "argv": argv, "truncated": false}))
}

fn search(root: &Path, arguments_json: &str) -> Result<Value, String> {
    let query = web_search::parse_call(arguments_json)?;
    let disclosure = disclose(root)?;
    Ok(json!({
        "kind": "search",
        "endpoint": visible(&disclosure.endpoint),
        "key": disclosure.key_note(),
        "query": visible(&query),
        "truncated": false,
    }))
}

type Propose = fn(
    &Path,
    &str,
    crate::capability::file_mutation::FileMutationKind,
    &str,
) -> Result<FileMutationDiff, CapabilityError>;

fn write(root: &Path, arguments_json: &str, propose: Propose) -> Result<Value, String> {
    let call = write_file::parse_call(arguments_json)?;
    let diff = propose(root, &call.path, call.kind, &call.content)?;
    Ok(change(&diff, diff.kind_label))
}

/// The change to the file, and how each edit was matched: a match that ignores white space is
/// not an exact one, and the person can see that.
fn patch(root: &Path, arguments_json: &str) -> Result<Value, String> {
    let (path, edits) = parse_patch_call(arguments_json)?;
    let (diff, reports) = propose_file_patch(root, &path, &edits)?;
    let mut value = change(&diff, "patch");
    value["edits"] = reports.iter().map(matched).collect();
    Ok(value)
}

fn matched(report: &EditReport) -> Value {
    let level = match report.level {
        MatchLevel::Exact => "exact",
        MatchLevel::TrailingSpace => "trailing_space",
        MatchLevel::Trimmed => "trimmed",
    };
    json!({"match": level, "replacements": report.replacements})
}

fn change(diff: &FileMutationDiff, kind: &str) -> Value {
    let compact = compact::compact(&diff.unified_diff);
    json!({
        "path": visible(&diff.path),
        "kind": kind,
        "existed_before": diff.existed_before,
        "before_sha256": diff.before_sha256,
        "after_sha256": diff.after_sha256,
        "after_bytes": diff.after_bytes,
        "additions": compact.additions,
        "deletions": compact.deletions,
        "lines": compact.lines,
        "redacted": compact.redacted,
        "truncated": compact.truncated,
    })
}

#[cfg(test)]
mod tests;
