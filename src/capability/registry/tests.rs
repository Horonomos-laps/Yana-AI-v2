use super::*;
use crate::capability::config_trust::{testing, ConfigKind};
use std::collections::BTreeSet;

fn names(descriptors: &[&CapabilityDescriptor]) -> Vec<&'static str> {
    descriptors.iter().map(|d| d.name).collect()
}

#[test]
fn exactly_what_this_version_can_run_is_listed() {
    let manifest = Manifest::all();
    let listed = names(&manifest.descriptors().iter().collect::<Vec<_>>());
    assert_eq!(
        listed,
        [
            "repo.tree",
            "repo.read",
            "repo.search",
            "git.status",
            "git.diff",
            "host.summary",
            "harness.audit",
            "command.validate",
            "web.search",
            "command.execute",
            "file.write",
            "config.write",
            "file.patch",
        ]
    );
    for missing in [
        "process.list",
        "process.inspect",
        "mcp.call",
        "lsp.query",
        "browser.fetch",
        "does.not.exist",
    ] {
        assert!(manifest.get(missing).is_none(), "{missing}");
    }
}

#[test]
fn each_capability_is_found_by_both_of_its_names() {
    let manifest = Manifest::all();
    let mut tool_names = BTreeSet::new();
    for descriptor in manifest.descriptors() {
        assert_eq!(manifest.get(descriptor.name).unwrap().name, descriptor.name);
        let by_tool = manifest.get_by_tool_name(descriptor.tool_name).unwrap();
        assert_eq!(by_tool.name, descriptor.name, "a tool name is used twice");
        assert!(tool_names.insert(descriptor.tool_name));
        // What the model services accept as a name.
        let plain = |c: char| c.is_ascii_lowercase() || c == '_';
        assert!(descriptor.tool_name.chars().all(plain));
        assert_eq!(descriptor.input_schema["type"], "object");
        assert!(descriptor.input_schema["properties"].is_object());
    }
    let run = manifest.get_by_tool_name("run_command").unwrap();
    assert_eq!(run.name, "command.execute");
    assert!(manifest.get_by_tool_name("unknown_tool").is_none());
}

#[test]
fn whatever_changes_something_needs_a_person() {
    let manifest = Manifest::all();
    let mut changing = Vec::new();
    for descriptor in manifest.descriptors() {
        if descriptor.access_mode == AccessMode::Mutating {
            changing.push(descriptor.name);
            assert_eq!(descriptor.risk_tier, RiskTier::High);
            assert_eq!(
                descriptor.approval,
                ApprovalRequirement::HumanApprovalPerCall
            );
        }
    }
    let expected = [
        "command.execute",
        "file.write",
        "config.write",
        "file.patch",
    ];
    assert_eq!(changing, expected);
}

#[test]
fn a_search_reads_but_still_needs_a_person() {
    let manifest = Manifest::all();
    let search = manifest.get("web.search").unwrap();
    assert_eq!(search.access_mode, AccessMode::ReadOnly);
    assert_eq!(search.approval, ApprovalRequirement::HumanApprovalPerCall);
    assert!(!search.only_looks());
    assert!(manifest.get("repo.read").unwrap().only_looks());
    assert!(!manifest.get("file.write").unwrap().only_looks());
}

#[test]
fn a_search_is_available_only_with_a_confirmed_configuration() {
    let manifest = Manifest::all();
    let offered = |root: &Path| names(&manifest.available(root)).contains(&"web.search");
    let empty = tempfile::tempdir().unwrap();
    assert!(!offered(empty.path()));

    let config = r#"{"endpoint":"https://search.example/"}"#;
    let (_keep, root) = testing::project_with(ConfigKind::WebSearch, config);
    assert!(!offered(&root), "nobody has confirmed it");
    testing::confirm(&root, ConfigKind::WebSearch);
    assert!(offered(&root));
    let other = r#"{"endpoint":"https://other.example/"}"#;
    std::fs::write(root.join(".yana-ai/web-search.json"), other).unwrap();
    assert!(!offered(&root), "it changed after it was confirmed");
}

#[test]
fn commands_and_git_are_available_only_where_they_can_run() {
    let empty = tempfile::tempdir().unwrap();
    let manifest = Manifest::all();
    let offered = names(&manifest.available(empty.path()));
    for name in ["command.execute", "git.status", "git.diff"] {
        assert_eq!(offered.contains(&name), cfg!(unix), "{name}");
    }
    assert!(offered.contains(&"repo.read") && offered.contains(&"file.write"));
}

/// The names in the list are the ones the observations carry.
#[test]
fn an_observation_says_the_name_it_is_listed_under() {
    use crate::capability as c;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "word\n").unwrap();
    let root = dir.path();
    let observations = [
        ("repo_tree", c::repo::repo_tree(root, ".", 1)),
        ("read_file", c::repo::read_file(root, "a.txt")),
        ("search_code", c::repo::search_code(root, ".", "WORD")),
        ("host_summary", c::host_summary(root)),
        ("harness_audit", c::harness::harness_audit(root)),
    ];
    for (tool, observation) in observations {
        let value: Value = serde_json::from_str(&observation.unwrap()).unwrap();
        let listed = Manifest::all().get_by_tool_name(tool).unwrap().name;
        assert_eq!(value["capability"], listed);
    }
}
