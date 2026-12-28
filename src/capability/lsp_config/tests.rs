use super::*;
use crate::capability::config_trust::testing::{confirm, project_with};
use serde_json::json;

const KIND: ConfigKind = ConfigKind::LspServers;

fn load(json: &str) -> Result<Vec<LspServer>, CapabilityError> {
    parse_servers(json.as_bytes())
}

#[test]
fn a_valid_entry_is_read_with_its_extensions_and_the_shared_fields() {
    let (_keep, root) = project_with(
        KIND,
        r#"{"servers":[{"name":"rust","command":"rust-analyzer","args":["--stdio"],
        "env":["RUST_LOG"],"timeout_secs":90,"extensions":["rs","toml"]},
        {"name":"plain","command":"x"}]}"#,
    );
    let refused = find_lsp_server(&root, "rust").unwrap_err().to_string();
    assert!(refused.contains("not trusted"), "{refused}");
    assert!(refused.contains("yana-rt trust allow lsp-servers"));
    confirm(&root, KIND);
    let found = find_lsp_server(&root, "rust").unwrap();
    assert_eq!(found.server.command, "rust-analyzer");
    assert_eq!(found.server.args, ["--stdio"]);
    assert_eq!(found.server.env, ["RUST_LOG"]);
    assert_eq!(found.extensions, ["rs", "toml"]);
    assert_eq!(found.timeout_secs(), 90);
    let plain = find_lsp_server(&root, "plain").unwrap();
    assert_eq!(plain.timeout_secs(), DEFAULT_TIMEOUT_SECS);
    let missing = find_lsp_server(&root, "go");
    assert!(matches!(missing, Err(CapabilityError::NotFound { .. })));
}

#[test]
fn invalid_entries_are_refused_whole() {
    for bad in [
        r#"{"servers":[{"name":"Bad Name","command":"x"}]}"#,
        r#"{"servers":[{"name":"a","command":"./server"}]}"#,
        r#"{"servers":[{"name":"a","command":"bin/server"}]}"#,
        r#"{"servers":[{"name":"a","command":"../server"}]}"#,
        r#"{"servers":[{"name":"a","command":"-x"}]}"#,
        r#"{"servers":[{"name":"a","command":".\\server.exe"}]}"#,
        r#"{"servers":[{"name":"a","command":"sub\\server.exe"}]}"#,
        r#"{"servers":[{"name":"a","command":"C:server.exe"}]}"#,
        r#"{"servers":[],"other":1}"#,
        r#"{"servers":[{"name":"a","command":"x","env":["LD_PRELOAD"]}]}"#,
        r#"{"servers":[{"name":"a","command":"x","timeout_secs":9999}]}"#,
        r#"{"servers":[{"name":"a","command":"café"}]}"#,
        r#"{"servers":[{"name":"a","command":"x","extensions":[".rs"]}]}"#,
        r#"{"servers":[{"name":"a","command":"x","extensions":["RS"]}]}"#,
        r#"{"servers":[{"name":"a","command":"x","extensions":[""]}]}"#,
        r#"{"servers":[{"name":"a","command":"x","extensions":["aaaaaaaaaaaaaaaaa"]}]}"#,
        r#"{"servers":[{"name":"a","command":"x"},{"name":"a","command":"y"}]}"#,
        r#"{"servers":"no"}"#,
        "not json",
    ] {
        assert!(load(bad).is_err(), "{bad}");
    }
    let many: Vec<String> = (0..=MAX_EXTENSIONS).map(|n| format!("e{n}")).collect();
    let entry = json!({"name": "a", "command": "x", "extensions": many});
    assert!(load(&json!({ "servers": [entry] }).to_string()).is_err());
}

#[test]
fn a_misspelt_repeated_or_foreign_key_is_refused() {
    for (field, expected) in [
        (r#""extension":["rs"]"#, "unknown field"),
        (r#""timeout":5"#, "unknown field"),
        (r#""arg":["--stdio"]"#, "unknown field"),
        // Means something for an MCP server only.
        (r#""allowed_tools":[]"#, "unknown field"),
        (r#""extensions":["rs"],"extensions":[]"#, "duplicate field"),
        (r#""command":"y""#, "duplicate field"),
    ] {
        let json = format!(r#"{{"servers":[{{"name":"a","command":"x",{field}}}]}}"#);
        let error = load(&json).unwrap_err().to_string();
        assert!(error.contains(expected), "{field}: {error}");
    }
}

#[test]
fn a_server_answers_only_for_its_extensions_and_an_empty_list_means_any() {
    let servers = load(
        r#"{"servers":[{"name":"rust","command":"x","extensions":["rs","toml"]},
        {"name":"any","command":"x"}]}"#,
    )
    .unwrap();
    for ok in ["src/lib.rs", "Cargo.TOML", "a/b/c.rs"] {
        assert!(servers[0].check_extension(ok).is_ok(), "{ok}");
    }
    for bad in ["src/app.py", "Makefile", "lib.rs.bak", ".rs"] {
        assert!(servers[0].check_extension(bad).is_err(), "{bad}");
    }
    assert!(servers[1].check_extension("anything.xyz").is_ok());
}

#[test]
fn an_absolute_path_and_a_program_name_are_both_fine() {
    for command in [
        "/usr/local/bin/rust-analyzer",
        "rust-analyzer",
        "typescript-language-server",
    ] {
        let entry = json!({"name": "a", "command": command});
        assert!(load(&json!({ "servers": [entry] }).to_string()).is_ok());
    }
}
