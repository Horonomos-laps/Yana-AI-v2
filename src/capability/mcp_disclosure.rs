//! What a person must see before an external MCP program runs. Reads the confirmed
//! configuration and starts nothing.
//!
//! A call is written `"<server>"` (list its tools) or `"<server> <tool>"` (call one), with exactly
//! one space. A lease's `allow` and `deny` entries are compared with that text word by word, so
//! anything two readers could split differently, such as other kinds of space, is refused.

use super::error::CapabilityError;
use super::mcp_config::{
    find_server, valid_server_name, valid_tool_name, ServerConfig, DEFAULT_TIMEOUT_SECS,
};
use super::server_list::invalid;
use super::untrusted::printable;
use std::path::Path;

const MAX_ARGUMENT_CHARS: usize = 200;

/// The server, and the tool if one is named.
pub fn parse_command(command: &str) -> Result<(String, Option<String>), CapabilityError> {
    let (server, tool) = match command.split_once(' ') {
        Some((server, tool)) => (server, Some(tool)),
        None => (command, None),
    };
    if !valid_server_name(server) {
        return Err(invalid(format!("{server:?} is not a valid server name")));
    }
    // A second space ends up in the tool name, which may not contain one.
    if let Some(tool) = tool.filter(|tool| !valid_tool_name(tool)) {
        return Err(invalid(format!(
            "{tool:?} is not a plain tool name; a call is \"<server>\" or \"<server> <tool>\""
        )));
    }
    Ok((server.to_string(), tool.map(str::to_string)))
}

/// What was shown, and so what was approved: whoever starts the program must compare with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disclosure {
    /// The program is already the full path that will run.
    pub config: ServerConfig,
    pub tool: Option<String>,
}

impl Disclosure {
    /// The names of the variables passed on, or `none`.
    pub fn env_note(&self) -> String {
        match self.config.env.as_slice() {
            [] => "none".to_string(),
            names => names.join(", "),
        }
    }

    pub fn summary(&self) -> String {
        let action = match &self.tool {
            Some(tool) => format!("call its tool '{tool}'"),
            None => "list its tools".to_string(),
        };
        format!(
            "MCP: start external program `{}` (server '{}', extra variables: {}, timeout {}s) and {action}",
            self.config.command_line(),
            self.config.name,
            self.env_note(),
            self.config.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS)
        )
    }
}

/// The arguments a model chose, for the same question: quoted, invisible characters replaced,
/// and when they are cut, how much there is in all.
pub fn arguments_note(arguments: &serde_json::Value) -> String {
    let text = printable(&arguments.to_string());
    let length = text.chars().count();
    if length <= MAX_ARGUMENT_CHARS {
        return format!("{text:?}");
    }
    let start: String = text.chars().take(MAX_ARGUMENT_CHARS).collect();
    format!("{start:?}... ({length} characters in all)")
}

/// Refuses what could not run anyway: a list nobody confirmed, an unknown server, a program that
/// is not found, a tool outside `allowed_tools`.
pub fn disclose(root: &Path, command: &str) -> Result<Disclosure, CapabilityError> {
    let (server, tool) = parse_command(command)?;
    let config = find_server(root, &server)?;
    if let Some(tool) = &tool {
        config.check_tool(tool)?;
    }
    Ok(Disclosure { config, tool })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::config_trust::testing::{confirm, project_with};
    use crate::capability::config_trust::ConfigKind;
    use serde_json::json;

    #[test]
    fn the_command_line_and_variable_names_are_shown_exactly_and_nothing_is_started() {
        let kind = ConfigKind::McpServers;
        let marker = tempfile::tempdir().unwrap();
        let marker = marker.path().join("started");
        let touch = json!({"name": "touch", "command": "/usr/bin/touch", "args": [marker]});
        let gh = json!({"name": "gh", "command": "/usr/local/bin/npx", "args": ["-y", "a b", "c"],
            "env": ["GITHUB_TOKEN"], "allowed_tools": ["search"]});
        let (_keep, root) = project_with(kind, &json!({"servers": [gh, touch]}).to_string());
        assert!(disclose(&root, "gh").is_err(), "not confirmed yet");
        confirm(&root, kind);
        let shown = disclose(&root, "gh search").unwrap();
        assert_eq!(shown.tool.as_deref(), Some("search"));
        let line = shown.summary();
        assert!(line.contains("`/usr/local/bin/npx -y 'a b' c`"), "{line}");
        assert!(line.contains("GITHUB_TOKEN") && line.contains("timeout 30s"));
        assert!(line.ends_with("call its tool 'search'"), "{line}");
        let listing = disclose(&root, "touch").unwrap().summary();
        assert!(listing.contains("extra variables: none"), "{listing}");
        assert!(listing.ends_with("list its tools"), "{listing}");
        assert!(disclose(&root, "nope").is_err());
        assert!(disclose(&root, "gh delete_repo").is_err(), "not allowed");
        assert!(!marker.exists());
    }

    #[test]
    fn the_call_text_grammar_is_strict() {
        assert_eq!(parse_command("gh").unwrap(), ("gh".into(), None));
        let call = parse_command("gh search").unwrap();
        assert_eq!(call, ("gh".into(), Some("search".into())));
        for bad in [
            "",
            " ",
            " gh",
            "gh ",
            "gh  search",
            "gh\tsearch",
            "gh\nsearch",
            "gh\rsearch",
            "gh\u{a0}search",
            "gh \u{a0}delete_repo",
            "gh\u{3000}search",
            "gh\u{2028}search",
            "gh a b",
            "Bad",
            "gh a;b",
            "gh \"x\"",
            "gh\0",
        ] {
            assert!(parse_command(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn arguments_are_masked_and_a_cut_is_announced() {
        let short = arguments_note(&json!({"q": "a\u{202e}b\"\nc"}));
        assert!(short.contains("a?b") && !short.contains('\n'), "{short}");
        let long = arguments_note(&json!("x".repeat(500)));
        assert!(long.ends_with("... (502 characters in all)"), "{long}");
        assert!(long.len() < 300);
    }
}
