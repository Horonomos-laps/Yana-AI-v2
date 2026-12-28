use super::compact::{MAX_LINES, MAX_LINE_CHARS};
use super::*;
use crate::capability::config_trust::ConfigKind;
use crate::capability::registry::{testing, Manifest};
use std::fs;

struct Repo(tempfile::TempDir);

impl Repo {
    fn with(name: &str, text: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(name), text).unwrap();
        Self(dir)
    }

    fn preview(&self, tool: &str, arguments: Value) -> Value {
        for_call(self.0.path(), tool, &arguments.to_string()).unwrap()
    }

    fn overwrite(&self, path: &str, content: &str) -> Value {
        let arguments = json!({"path": path, "content": content, "kind": "overwrite"});
        self.preview("write_file", arguments)
    }
}

fn lines(preview: &Value) -> Vec<&str> {
    let lines = preview["lines"].as_array().expect("a preview with lines");
    lines.iter().map(|line| line.as_str().unwrap()).collect()
}

fn error(preview: &Value) -> &str {
    assert!(preview.get("lines").is_none());
    preview["error"].as_str().expect("an error")
}

#[test]
fn every_tool_that_needs_a_person_has_a_preview_and_no_other() {
    let dir = tempfile::tempdir().unwrap();
    for descriptor in Manifest::all().descriptors() {
        let preview = for_call(dir.path(), descriptor.tool_name, "{}");
        assert_eq!(
            preview.is_some(),
            !descriptor.only_looks(),
            "{}",
            descriptor.name
        );
    }
    assert!(for_call(dir.path(), "unknown", "{}").is_none());
}

#[test]
fn a_command_is_shown_as_the_arguments_that_would_be_passed_on() {
    let repo = Repo::with("a", "");
    let call = json!({"command": "printf '%s' 'a b' \"x\u{202e}y\nz\""});
    let preview = repo.preview("run_command", call);
    assert_eq!(preview["command"], "printf '%s' 'a b' 'x\\u{202e}y\\nz'");
    assert_eq!(
        preview["argv"],
        json!(["printf", "%s", "a b", "x\\u{202e}y\\nz"])
    );
    let denied = repo.preview("run_command", json!({"command": "rm -rf /"}));
    assert!(error(&denied).contains("guard refuses"));
}

#[test]
fn a_search_shows_where_the_query_goes() {
    let config = r#"{"endpoint":"https://search.example/q","api_key_env":"YANA_SEARCH_KEY"}"#;
    let (_keep, root) = testing::project_with(ConfigKind::WebSearch, config);
    let call = r#"{"query":"rust"}"#;
    let unconfirmed = for_call(&root, "web_search", call).unwrap();
    assert!(error(&unconfirmed).contains("trust allow"));
    testing::confirm_search(&root);
    let preview = for_call(&root, "web_search", call).unwrap();
    assert_eq!(preview["endpoint"], "https://search.example/q");
    assert_eq!(preview["query"], "rust");
    assert!(preview["key"].as_str().unwrap().contains("YANA_SEARCH_KEY"));
}

#[test]
fn only_the_changed_lines_and_a_little_around_them_are_shown() {
    let before: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    let repo = Repo::with("a.txt", &before);
    let after = before
        .replace("line 20\n", "line twenty\n")
        .replace("line 35\n", "");
    let preview = repo.overwrite("a.txt", &after);
    assert_eq!(preview["kind"], "overwrite");
    assert_eq!(
        (&preview["additions"], &preview["deletions"]),
        (&json!(1), &json!(2))
    );
    assert_eq!(preview["truncated"], false);
    assert!(preview["before_sha256"].is_string() && preview["after_sha256"].is_string());
    let expected = [
        "  line 18",
        "  line 19",
        "- line 20",
        "+ line twenty",
        "  line 21",
        "  line 22",
        "  …",
        "  line 33",
        "  line 34",
        "- line 35",
        "  line 36",
        "  line 37",
    ];
    assert_eq!(lines(&preview), expected);
}

#[test]
fn a_new_file_and_a_configuration_are_previewed_without_writing() {
    let repo = Repo::with("a", "");
    let root = repo.0.path();
    fs::create_dir_all(root.join("core/config")).unwrap();
    let call = json!({"path": "b.json", "content": "{}\n", "kind": "create"});
    let file = repo.preview("write_file", call.clone());
    assert_eq!(
        (&file["existed_before"], &file["path"]),
        (&json!(false), &json!("b.json"))
    );
    let config = repo.preview("write_config", call);
    assert_eq!(config["path"], "core/config/b.json");
    assert_eq!(lines(&config), ["+ {}"]);
    assert!(!root.join("b.json").exists() && !root.join("core/config/b.json").exists());
}

#[test]
fn a_patch_shows_the_change_and_how_each_edit_matched() {
    let text = "fn main() {\n    let x = 1;\n}\n";
    let repo = Repo::with("a.rs", text);
    let patch = |old: &str| {
        let edits = json!([{"old": old, "new": "let x = 2;"}]);
        repo.preview("patch_file", json!({"path": "a.rs", "edits": edits}))
    };
    let preview = patch("let x = 1;");
    assert_eq!(preview["kind"], "patch");
    assert_eq!(
        preview["edits"],
        json!([{"match": "exact", "replacements": 1}])
    );
    assert!(lines(&preview).contains(&"+     let x = 2;"));
    assert!(patch("let y = 1;")["error"].is_string());
    assert_eq!(
        fs::read_to_string(repo.0.path().join("a.rs")).unwrap(),
        text
    );
}

#[test]
fn a_call_that_cannot_work_gives_the_reason() {
    let repo = Repo::with("a.txt", "a");
    let create = |path: &str| {
        let call = json!({"path": path, "content": "x", "kind": "create"});
        repo.preview("write_file", call)
    };
    assert!(error(&create("a.txt")).contains("already exists"));
    assert!(create("../b.txt")["error"].is_string());
    assert!(create("no/such/b.txt")["error"].is_string());
    assert!(!error(&create("../\u{202e}x")).contains('\u{202e}'));
    assert!(!repo.0.path().join("no").exists());
    let bad = for_call(repo.0.path(), "write_file", "not json").unwrap();
    assert!(error(&bad).contains("path, content and kind"));
}

#[test]
fn an_added_line_is_never_hidden_but_an_old_secret_is() {
    let repo = Repo::with("c.txt", "API_KEY=abc123\nplain\n");
    let preview = repo.overwrite("c.txt", "run_anything() # TOKEN\nplain\n");
    let shown = lines(&preview);
    assert!(shown.contains(&"+ run_anything() # TOKEN"), "{shown:?}");
    assert!(shown.contains(&"- [redacted — may reference a secret]"));
    assert!(!preview.to_string().contains("abc123"));
    assert_eq!(preview["redacted"], 1);
}

#[test]
fn unseen_characters_in_a_change_are_spelled_out() {
    let repo = Repo::with("a.txt", "a\n");
    let preview = repo.overwrite("a.txt", "\tif x\u{2066} // \u{1b}[8mhidden\u{a0}\r\n");
    let shown = lines(&preview);
    let expected = "+ \tif x\\u{2066} // \\u{1b}[8mhidden\\u{a0}\\r";
    assert!(shown.contains(&expected), "{shown:?}");
}

#[test]
fn what_is_cut_is_said_to_be_cut() {
    let repo = Repo::with("a.txt", "a\n");
    let long = format!("{}rest", "x".repeat(MAX_LINE_CHARS));
    let preview = repo.overwrite("a.txt", &format!("{long}\n"));
    assert_eq!(preview["truncated"], true);
    assert!(lines(&preview)
        .iter()
        .any(|line| line.ends_with("x… (4 more characters)")));

    let rows = |n: usize| -> String { (0..n).map(|n| format!("row {n}\n")).collect() };
    let fits = repo.overwrite("a.txt", &rows(MAX_LINES - 1));
    assert_eq!(
        (lines(&fits).len(), &fits["truncated"]),
        (MAX_LINES, &json!(false))
    );
    let more = repo.overwrite("a.txt", &rows(500));
    assert_eq!(
        (lines(&more).len(), &more["truncated"]),
        (MAX_LINES, &json!(true))
    );
    assert_eq!(more["additions"], 500);
}

#[test]
fn a_preview_stands_for_one_call_only() {
    let repo = Repo::with("a.txt", "a\n");
    let command = |text: &str| repo.preview("run_command", json!({"command": text}));
    assert_eq!(command("echo a"), command("echo a"));
    let (character, spelled) = (command("echo 'a \u{202e}'"), command("echo 'a \\u{202e}'"));
    assert_eq!(character["command"], spelled["command"]);
    assert_ne!(character, spelled);

    // The same start, and a difference only in the part that is not shown.
    let rows = |last: &str| format!("{}{last}\n", "row\n".repeat(MAX_LINES * 2));
    let (one, other) = (
        repo.overwrite("a.txt", &rows("x")),
        repo.overwrite("a.txt", &rows("y")),
    );
    assert_eq!(one["lines"], other["lines"]);
    assert_ne!(one["after_sha256"], other["after_sha256"]);

    // The same call after the file has changed.
    let before = repo.overwrite("a.txt", "b\n");
    assert_eq!(before, repo.overwrite("a.txt", "b\n"));
    fs::write(repo.0.path().join("a.txt"), "c\n").unwrap();
    assert_ne!(before, repo.overwrite("a.txt", "b\n"));
}
