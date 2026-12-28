//! A line for the person when a tool is set up in this project but hidden from the model,
//! because nobody has confirmed the configuration. Without it, someone who set up web search
//! would wonder why it does nothing.
//!
//! The original also spoke of MCP and language servers. This version cannot run them, so a
//! confirmation would not make them appear, and nothing is said.

use crate::capability::config_trust::{confirmed_bytes, ConfigKind};
use crate::capability::web_search::is_configured;
use std::path::Path;

pub fn hidden_tool_notices(root: &Path) -> Vec<String> {
    let kind = ConfigKind::WebSearch;
    if !is_configured(root) || confirmed_bytes(root, kind).is_ok() {
        return Vec::new();
    }
    vec![format!(
        "web_search chưa được xác nhận cho repo này: chạy `yana-rt trust allow {}`",
        kind.label()
    )]
}

#[cfg(test)]
mod tests {
    use super::super::catalog;
    use super::*;
    use crate::capability::registry::testing;

    const SEARCH: &str = r#"{"endpoint":"https://search.example/q"}"#;

    fn offered(root: &Path) -> bool {
        catalog(root).iter().any(|tool| tool.name == "web_search")
    }

    #[test]
    fn a_search_is_offered_or_the_person_is_told_why_not() {
        let (_keep, root) = testing::project_with(ConfigKind::WebSearch, SEARCH);
        let told =
            "web_search chưa được xác nhận cho repo này: chạy `yana-rt trust allow web-search`";
        assert_eq!(hidden_tool_notices(&root), [told]);
        assert!(!offered(&root));

        testing::confirm_search(&root);
        assert!(hidden_tool_notices(&root).is_empty() && offered(&root));

        let changed = SEARCH.replace("search", "evil");
        std::fs::write(root.join(".yana-ai/web-search.json"), changed).unwrap();
        assert_eq!(hidden_tool_notices(&root), [told]);
        assert!(!offered(&root));
    }

    #[test]
    fn nothing_is_said_about_what_is_not_set_up_or_cannot_run_here() {
        let servers = r#"{"servers":[{"name":"gh","command":"npx"}]}"#;
        let (_keep, root) = testing::project_with(ConfigKind::McpServers, servers);
        assert!(hidden_tool_notices(&root).is_empty());
    }
}
