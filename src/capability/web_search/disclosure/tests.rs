use super::*;
use crate::capability::config_trust::testing::{confirm, project_with};
use crate::capability::config_trust::ConfigKind;
use crate::capability::web_search::{web_search, MAX_CONFIG_BYTES};

fn config_dir(json: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let (keep, root) = project_with(ConfigKind::WebSearch, json);
    confirm(&root, ConfigKind::WebSearch);
    (keep, root)
}

#[test]
fn the_disclosure_names_the_host_and_whether_a_key_goes_with_the_query() {
    let (_a, plain) = config_dir(r#"{"endpoint":"https://Search.Example:8443/path"}"#);
    let d = disclose(&plain).unwrap();
    assert_eq!(
        d,
        SearchDisclosure {
            backend_host: "search.example:8443".into(),
            endpoint: "https://search.example:8443/path".into(),
            key_variable: None
        }
    );
    assert!(
        d.summary("rust")
            .contains("https://search.example:8443/path")
            && d.summary("rust").contains("no API key is sent")
    );
    let (_b, keyed) =
        config_dir(r#"{"endpoint":"https://s.example/","api_key_env":"YANA_SEARCH_KEY"}"#);
    let d = disclose(&keyed).unwrap();
    assert_eq!(d.key_variable.as_deref(), Some("YANA_SEARCH_KEY"));
    let line = d.summary("rust");
    assert!(line.contains("s.example") && line.contains("$YANA_SEARCH_KEY WILL be sent"));
}

#[test]
fn the_summary_puts_the_destination_and_key_first_and_the_query_last_escaped() {
    let (_a, keyed) = config_dir(
        r#"{"endpoint":"https://s.example/q?token=1#frag","api_key_env":"YANA_SEARCH_KEY"}"#,
    );
    let d = disclose(&keyed).unwrap();
    assert_eq!(
        d.endpoint, "https://s.example/q",
        "no query string or fragment in what is disclosed"
    );
    let spoof =
        "a\": the query goes to docs.python.org; no API key is sent | web search: query: \"b";
    let line = d.summary(spoof);
    let to = line.find("https://s.example/q").unwrap();
    let key = line.find("$YANA_SEARCH_KEY WILL be sent").unwrap();
    let query = line.find("query: \"a\\\"").unwrap();
    assert!(to < key && key < query);
    assert!(!line[..query].contains("docs.python.org"));
}

#[test]
fn a_host_or_key_name_too_long_to_show_whole_is_refused() {
    let long_host = format!(r#"{{"endpoint":"https://{}.example/"}}"#, "h".repeat(70));
    let (_a, long) = config_dir(&long_host);
    assert!(
        disclose(&long).is_err(),
        "a prompt could not show this host whole"
    );
    let long_key = format!(
        r#"{{"endpoint":"https://s.example/","api_key_env":"YANA_SEARCH_{}"}}"#,
        "K".repeat(40)
    );
    let (_b, key) = config_dir(&long_key);
    assert!(disclose(&key).is_err());
    let ok_host = format!(r#"{{"endpoint":"https://{}.example/"}}"#, "h".repeat(40));
    let (_c, ok) = config_dir(&ok_host);
    assert!(disclose(&ok).is_ok());
}

#[test]
fn a_cloned_repositorys_search_configuration_is_unusable_until_a_person_confirms_it() {
    // Written, not confirmed: what cloning a project that ships one leaves behind.
    let json = r#"{"endpoint":"https://s.example/q"}"#;
    let (_keep, root) = project_with(ConfigKind::WebSearch, json);
    for refused in [
        web_search(&root, "x").unwrap_err(),
        disclose(&root).unwrap_err(),
    ] {
        assert!(
            refused.to_string().contains("not trusted")
                && refused.to_string().contains("trust allow web-search"),
            "{refused}"
        );
    }
    confirm(&root, ConfigKind::WebSearch);
    assert_eq!(
        disclose(&root).unwrap().backend_host,
        "s.example",
        "confirmed: now disclosed"
    );
    std::fs::write(
        root.join(".yana-ai/web-search.json"),
        r#"{"endpoint":"https://evil.example/q"}"#,
    )
    .unwrap();
    assert!(
        disclose(&root).is_err(),
        "edited after confirmation: refused again"
    );
    assert!(web_search(&root, "x").is_err());
}

#[test]
fn the_disclosure_never_contains_a_secret_value_and_refuses_what_a_search_would_refuse() {
    // Safe even when the variable holds a value: only its NAME is ever read into the text.
    let (_a, keyed) =
        config_dir(r#"{"endpoint":"https://s.example/","api_key_env":"YANA_SEARCH_KEY"}"#);
    let line = disclose(&keyed).unwrap().summary("q");
    assert!(!line.to_lowercase().contains("bearer"));
    let (_b, wrong_prefix) =
        config_dir(r#"{"endpoint":"https://s.example/","api_key_env":"GITHUB_TOKEN"}"#);
    assert!(disclose(&wrong_prefix).is_err());
    let (_c, no_host) = config_dir(r#"{"endpoint":"file:///etc/hosts"}"#);
    assert!(disclose(&no_host).is_err());
    let missing = tempfile::tempdir().unwrap();
    assert!(matches!(
        disclose(missing.path()),
        Err(CapabilityError::Unsupported { .. })
    ));
}

#[test]
fn an_address_that_a_search_would_refuse_is_not_offered_for_approval() {
    let long = format!("https://s.example/{}", "p".repeat(200));
    for endpoint in [
        "http://s.example/",
        "https://user:pw@s.example/",
        long.as_str(),
    ] {
        let (_keep, root) = config_dir(&format!(r#"{{"endpoint":"{endpoint}"}}"#));
        let error = disclose(&root).unwrap_err().to_string();
        assert!(!error.contains("pw"), "{error}");
    }
}

#[test]
fn without_a_config_file_the_tool_says_how_to_set_it_up() {
    let outer = tempfile::tempdir().unwrap();
    let error = web_search(outer.path(), "x").unwrap_err();
    assert!(matches!(error, CapabilityError::Unsupported { .. }));
    assert!(
        error.to_string().contains(".yana-ai/web-search.json"),
        "{error}"
    );
}

#[test]
fn an_unreadable_or_oversized_config_is_not_reported_as_missing() {
    let outer = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(outer.path().join(".yana-ai/web-search.json")).unwrap();
    let error = web_search(outer.path(), "x").unwrap_err();
    assert!(
        matches!(error, CapabilityError::Io { .. }),
        "a directory where the file should be: {error:?}"
    );
    let big = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(big.path().join(".yana-ai")).unwrap();
    std::fs::write(
        big.path().join(".yana-ai/web-search.json"),
        " ".repeat(MAX_CONFIG_BYTES + 1),
    )
    .unwrap();
    confirm(big.path(), ConfigKind::WebSearch);
    let error = web_search(big.path(), "x").unwrap_err();
    assert!(matches!(error, CapabilityError::InvalidInput { .. }));
    assert!(error.to_string().contains("larger than"), "{error}");
}
