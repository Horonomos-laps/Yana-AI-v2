//! Which fields of a tool call can reach the receipt signing key.
//!
//! `self_mod` used to look at three field names (`path`, `file_path`,
//! `target_file`). Other tools name their target differently (`notebook_path`),
//! search recursively from a directory (Grep), or take free-form arguments
//! (MCP servers). This module reads the raw tool input instead of a fixed struct.
//! String-level check, not a sandbox: see `key_paths.rs`.

use super::key_paths::{
    command_mentions_signing_key, command_names_key_file, search_root_reaches_key,
    signing_key_path_hit,
};
use serde_json::Value;

/// Tools that read or write the file named by one of `PATH_FIELDS`.
const FILE_TOOLS: [&str; 13] = [
    "Read",
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
    "read_file",
    "write_file",
    "edit_file",
    "patch_file",
    "create_file",
    "overwrite_file",
    "str_replace_based_edit",
    "str_replace_editor",
];
/// Names under which the tools above carry their target (`notebook_path` is NotebookEdit's).
const PATH_FIELDS: [&str; 4] = ["path", "file_path", "target_file", "notebook_path"];

fn text<'a>(input: &'a Value, field: &str) -> Option<&'a str> {
    input.get(field).and_then(Value::as_str)
}

/// Every string anywhere inside `value`, including array items and nested objects.
fn any_string(value: &Value, test: &dyn Fn(&str) -> bool) -> bool {
    match value {
        Value::String(s) => test(s),
        Value::Array(items) => items.iter().any(|v| any_string(v, test)),
        Value::Object(map) => map.values().any(|v| any_string(v, test)),
        _ => false,
    }
}

/// The strings of a field that holds one path or a list of paths.
fn strings_of<'a>(input: &'a Value, field: &str) -> Vec<&'a str> {
    match input.get(field) {
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

/// Grep reads file contents from `path` downwards, so a start above the state
/// directory reaches the key without naming it. Its `pattern` is a regex over
/// contents, not a file name, so it is not inspected.
fn grep_reaches_key(input: &Value) -> bool {
    let mut roots = strings_of(input, "path");
    if roots.is_empty() {
        roots.push(""); // no path means the current directory
    }
    roots
        .iter()
        .any(|p| search_root_reaches_key(p) || signing_key_path_hit(p))
        || text(input, "glob").is_some_and(command_mentions_signing_key)
}

/// Longest string treated as a path in an MCP argument. Longer text is a body,
/// a comment or a script, not a file name.
const MAX_PATH_LIKE: usize = 1024;

/// Does this look like a path rather than prose? No whitespace, bounded length.
pub fn is_path_like(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_PATH_LIKE && !s.chars().any(char::is_whitespace)
}

/// MCP arguments: a path-like string is checked as a path; free text (a pull
/// request body, a commit message) only for a literal key file name, so that a
/// description that talks about the state directory is not refused.
fn mcp_touches_key(input: &Value) -> bool {
    use super::mcp_targets::{raw_strings, spellings};
    raw_strings(input).iter().any(|s| {
        if is_path_like(s) {
            spellings(s).iter().any(|f| signing_key_path_hit(f))
        } else {
            command_names_key_file(s)
        }
    })
}

/// Tools whose path fields must be strings or arrays of strings.
pub fn is_file_tool(tool: &str) -> bool {
    FILE_TOOLS.contains(&tool) || matches!(tool, "Grep" | "Glob")
}

pub fn touches_signing_key(tool: &str, input: &Value) -> bool {
    match tool {
        "Grep" => grep_reaches_key(input),
        // Glob lists names only, so the start directory and the pattern are what matter.
        "Glob" => {
            text(input, "path").is_some_and(signing_key_path_hit)
                || text(input, "pattern").is_some_and(command_mentions_signing_key)
        }
        t if t.to_lowercase().starts_with("mcp__") => mcp_touches_key(input),
        t if FILE_TOOLS.contains(&t) => PATH_FIELDS
            .iter()
            .filter_map(|f| input.get(f))
            .any(|v| any_string(v, &signing_key_path_hit)),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
