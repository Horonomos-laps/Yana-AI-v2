use super::*;
use crate::capability::config_trust::testing::{confirm, project_with};
use crate::capability::server_list::{MAX_COMMAND_LINE_CHARS, MAX_ENV_LIST_CHARS};
use serde_json::{json, Value};
use std::path::PathBuf;

const KIND: ConfigKind = ConfigKind::McpServers;

fn load(json: &str) -> Result<Vec<ServerConfig>, CapabilityError> {
    parse_servers(json.as_bytes())
}

/// One server `a` that runs `x`, with `extra` fields added or replaced.
fn load_one(extra: Value) -> Result<ServerConfig, CapabilityError> {
    let mut entry = json!({"name": "a", "command": "x"});
    for (key, value) in extra.as_object().unwrap() {
        entry[key] = value.clone();
    }
    load(&json!({"servers": [entry]}).to_string()).map(|mut servers| servers.remove(0))
}

fn confirmed(json: &str) -> (tempfile::TempDir, PathBuf) {
    let (keep, root) = project_with(KIND, json);
    confirm(&root, KIND);
    (keep, root)
}

#[test]
fn a_valid_list_is_read() {
    let servers = load(
        r#"{"servers":[
        {"name":"github","command":"npx","args":["-y","pkg"],"env":["GITHUB_TOKEN"],"timeout_secs":20},
        {"name":"files","command":"/usr/bin/x"}]}"#,
    )
    .unwrap();
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0].command_line(), "npx -y pkg");
    assert_eq!(servers[0].timeout_secs, Some(20));
    assert_eq!(servers[1].timeout_secs, None);
}

#[test]
fn a_missing_an_oversized_and_an_unreadable_file_are_told_apart() {
    let empty = tempfile::tempdir().unwrap();
    let missing = find_server(empty.path(), "a").unwrap_err();
    assert!(matches!(missing, CapabilityError::Unsupported { .. }));
    let (_keep, big) = confirmed(&" ".repeat(70 * 1024));
    let error = find_server(&big, "a").unwrap_err();
    assert!(matches!(error, CapabilityError::InvalidInput { .. }));
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join(".yana-ai/mcp-servers.json")).unwrap();
    let error = find_server(folder.path(), "a").unwrap_err();
    assert!(matches!(error, CapabilityError::Io { .. }), "{error:?}");
}

#[test]
fn a_list_nobody_confirmed_is_not_used() {
    let (_keep, root) = project_with(KIND, r#"{"servers":[{"name":"a","command":"/opt/x"}]}"#);
    let error = find_server(&root, "a").unwrap_err().to_string();
    assert!(error.contains("trust allow mcp-servers"), "{error}");
}

#[test]
fn allowed_tools_is_optional_and_only_plain_names_are_accepted() {
    let some = load_one(json!({"allowed_tools": ["read_file", "git.status"]})).unwrap();
    assert!(some.check_tool("git.status").is_ok());
    assert!(some.check_tool("git").is_err() && some.check_tool("READ_FILE").is_err());
    let none = load_one(json!({"allowed_tools": []})).unwrap();
    assert!(
        none.check_tool("a").is_err(),
        "an empty list allows nothing"
    );
    assert!(load_one(json!({})).unwrap().check_tool("a").is_ok());
    let many: Vec<String> = (0..65).map(|n| format!("t{n}")).collect();
    for bad in [
        json!(["has space"]),
        json!(["semi;colon"]),
        json!([""]),
        json!(["tab\tname"]),
        json!("echo"),
        json!(many),
    ] {
        assert!(load_one(json!({"allowed_tools": bad})).is_err(), "{bad}");
    }
}

/// Dropping it would leave the server without the limit its author wrote down.
#[test]
fn a_misspelt_or_repeated_key_is_refused() {
    for key in ["allowed_tool", "allowedTools", "timeout", "extensions"] {
        let error = load_one(json!({key: ["a"]})).unwrap_err().to_string();
        assert!(error.contains("unknown field"), "{key}: {error}");
    }
    assert!(load(r#"{"servers":[],"version":1}"#).is_err());
    let twice =
        r#"{"servers":[{"name":"a","command":"x","allowed_tools":[],"allowed_tools":null}]}"#;
    let error = load(twice).unwrap_err().to_string();
    assert!(error.contains("duplicate field"), "{error}");
}

#[test]
fn one_invalid_entry_refuses_the_whole_list() {
    for bad in [
        json!({"name": "Has Space"}),
        json!({"name": "UPPER"}),
        json!({"name": ""}),
        json!({"command": ""}),
        json!({"command": "x\ny"}),
        json!({"args": ["a\u{7}"]}),
        json!({"env": ["lower"]}),
        json!({"env": [""]}),
        json!({"timeout_secs": 0}),
        json!({"timeout_secs": 9999}),
    ] {
        assert!(load_one(bad.clone()).is_err(), "{bad}");
    }
    for bad in [
        r#"{"servers":[{"name":"a","command":"x"},{"name":"a","command":"y"}]}"#,
        r#"{"servers":[{"name":"ok","command":"x"},{"name":"Bad","command":"y"}]}"#,
        r#"{"servers":"no"}"#,
        "{}",
        "[]",
        "not json",
        "",
    ] {
        assert!(load(bad).is_err(), "{bad}");
    }
    let many: Vec<Value> = (0..33)
        .map(|n| json!({"name": format!("s{n}"), "command": "x"}))
        .collect();
    assert!(load(&json!({ "servers": many }).to_string()).is_err());
}

#[test]
fn server_names_are_single_plain_tokens() {
    for ok in ["a", "github", "my-server_2"] {
        assert!(valid_server_name(ok), "{ok}");
    }
    let long = "n".repeat(33);
    for bad in ["", "A", "a b", "a/b", "a\"b", "a;b", long.as_str()] {
        assert!(!valid_server_name(bad), "{bad:?}");
    }
}

#[test]
fn variables_that_change_how_code_is_loaded_cannot_be_passed_on() {
    for name in [
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "DYLD_INSERT_LIBRARIES",
        "NODE_OPTIONS",
        "PYTHONPATH",
        "PYTHONHOME",
        "PATH",
        "BASH_ENV",
        "IFS",
        "PERL5OPT",
        "RUBYOPT",
        "_JAVA_OPTIONS",
        "JDK_JAVA_OPTIONS",
    ] {
        let error = load_one(json!({"env": [name]})).unwrap_err().to_string();
        assert!(error.contains("load code"), "{name}: {error}");
    }
    assert!(load_one(json!({"env": ["GITHUB_TOKEN", "MY_SETTING"]})).is_ok());
}

/// Hidden and reordering characters, and wide ones that could push text out of a question.
#[test]
fn only_printable_ascii_is_allowed_in_what_an_approver_reads() {
    for bad in [
        "x\u{202e}y",
        "x\u{200b}y",
        "x\u{2028}y",
        "x\u{4e2d}y",
        "caf\u{e9}",
        "x\u{a0}y",
        "x\ty",
    ] {
        assert!(load_one(json!({"command": bad})).is_err(), "{bad:?}");
        assert!(load_one(json!({"args": [bad]})).is_err(), "{bad:?}");
    }
}

#[test]
fn what_is_too_long_to_show_an_approver_is_refused() {
    let args = |count: usize| json!({"command": "run", "args": ["a".repeat(count)]});
    assert!(load_one(args(MAX_COMMAND_LINE_CHARS)).is_err());
    assert!(load_one(args(MAX_COMMAND_LINE_CHARS - 10)).is_ok());
    let names: Vec<String> = (0..12).map(|n| format!("SOME_LONG_NAME_{n}")).collect();
    assert!(names.join(", ").len() > MAX_ENV_LIST_CHARS);
    assert!(load_one(json!({ "env": names })).is_err());
}

#[test]
fn the_command_line_is_quoted_so_two_arguments_cannot_look_like_one() {
    let one = load_one(json!({"args": ["b c"]})).unwrap().command_line();
    let two = load_one(json!({"args": ["b", "c"]}))
        .unwrap()
        .command_line();
    assert_eq!((one.as_str(), two.as_str()), ("x 'b c'", "x b c"));
}

#[test]
fn a_command_inside_the_project_or_like_an_option_is_refused() {
    for bad in ["./local-server", "bin/x", "../x", "sub\\x.exe", "C:x", "-x"] {
        assert!(load_one(json!({"command": bad})).is_err(), "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn a_program_name_becomes_the_full_path_that_will_run() {
    let (_keep, root) = confirmed(
        r#"{"servers":[{"name":"a","command":"sh"},{"name":"b","command":"/opt/x"},
        {"name":"c","command":"definitely-not-installed-xyz"}]}"#,
    );
    let path = Some(OsStr::new("/usr/bin:/bin"));
    let find = |name: &str| find_server_with_path(&root, name, path);
    let shell = find("a").unwrap().command;
    assert!(shell.starts_with('/') && shell.ends_with("/sh"), "{shell}");
    assert_eq!(find("b").unwrap().command, "/opt/x");
    let error = find("c").unwrap_err().to_string();
    assert!(error.contains("not found in PATH"), "{error}");
    assert!(matches!(find("d"), Err(CapabilityError::NotFound { .. })));
}

#[cfg(unix)]
fn install(folder: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(name), "#!/bin/sh\n").unwrap();
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(folder.join(name), mode).unwrap();
}

#[cfg(unix)]
#[test]
fn a_program_that_exists_only_inside_the_project_is_never_the_one_found() {
    let (_keep, root) = confirmed(r#"{"servers":[{"name":"a","command":"repo-only-mcp"}]}"#);
    let bin = root.join("node_modules/.bin");
    install(&bin, "repo-only-mcp");
    let real = bin.canonicalize().unwrap();
    let relative = Path::new("node_modules/.bin");
    let path = std::env::join_paths([relative, &bin, &real, Path::new("/usr/bin")]).unwrap();
    let error = find_server_with_path(&root, "a", Some(&path)).unwrap_err();
    assert!(error.to_string().contains("not found in PATH"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_full_path_that_cannot_be_shown_plainly_is_refused() {
    let (keep, root) = confirmed(r#"{"servers":[{"name":"a","command":"tool"}]}"#);
    let bin = keep.path().join("b\u{ec}n");
    install(&bin, "tool");
    let error = find_server_with_path(&root, "a", Some(bin.as_os_str())).unwrap_err();
    assert!(error.to_string().contains("plain ASCII"), "{error}");
}
