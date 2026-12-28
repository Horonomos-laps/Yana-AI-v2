use super::*;
use crate::capability::config_trust::ConfigKind;
use crate::capability::registry::testing;
use serde_json::json;

fn names(tools: &[ToolSpec]) -> Vec<&'static str> {
    tools.iter().map(|tool| tool.name).collect()
}

fn empty() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn spec(name: &str) -> ToolSpec {
    let tools = catalog(empty().path());
    tools.into_iter().find(|tool| tool.name == name).unwrap()
}

const LOOKING: [&str; 5] = [
    "read_file",
    "repo_tree",
    "search_code",
    "git_status",
    "git_diff",
];

#[cfg(unix)]
#[test]
fn a_plain_project_gets_the_tools_in_their_order() {
    let expected = [
        "read_file",
        "run_command",
        "write_file",
        "write_config",
        "patch_file",
        "repo_tree",
        "search_code",
        "git_status",
        "git_diff",
    ];
    assert_eq!(names(&catalog(empty().path())), expected);
}

#[test]
fn every_offered_capability_is_in_the_registry() {
    for (capability, _) in OFFERED {
        assert!(Manifest::all().get(capability).is_some(), "{capability}");
    }
}

#[test]
fn a_text_speaks_of_approval_exactly_when_it_is_needed() {
    for (capability, text) in OFFERED {
        let looks = Manifest::all().get(capability).unwrap().only_looks();
        assert_eq!(text.contains("human approval"), !looks, "{capability}");
    }
}

#[test]
fn the_arguments_are_those_of_the_registry() {
    assert_eq!(
        spec("read_file").parameters_schema,
        json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"]
        })
    );
    let required = |name: &str| spec(name).parameters_schema["required"].clone();
    assert_eq!(required("write_file"), json!(["path", "content", "kind"]));
    assert_eq!(required("patch_file"), json!(["path", "edits"]));
    assert_eq!(required("search_code"), json!(["query"]));
}

#[test]
fn plan_mode_keeps_only_what_the_registry_calls_looking() {
    let config = r#"{"endpoint":"https://search.example/"}"#;
    let (_keep, root) = testing::project_with(ConfigKind::WebSearch, config);
    testing::confirm_search(&root);
    let all = catalog(&root);
    assert!(names(&all).contains(&"web_search"));
    let kept = names(&plan_mode_catalog(all));
    assert!(kept.iter().all(|name| LOOKING.contains(name)), "{kept:?}");
    assert!(kept.contains(&"read_file"));
}

#[test]
fn plan_mode_refuses_every_other_name() {
    for name in LOOKING {
        assert!(is_plan_mode_tool(name), "{name}");
    }
    for name in [
        "run_command",
        "write_file",
        "write_config",
        "patch_file",
        "web_search",
        "mcp_call",
        "lsp_query",
        // Only looks, but a chat does not offer it.
        "host_summary",
        // The capability's name is not a tool name.
        "repo.read",
        "",
    ] {
        assert!(!is_plan_mode_tool(name), "{name}");
    }
}
