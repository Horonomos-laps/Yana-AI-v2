use super::*;
use std::fs;

fn project() -> (tempfile::TempDir, History) {
    let root = tempfile::tempdir().unwrap();
    let history = History::new(root.path());
    (root, history)
}

fn file(root: &tempfile::TempDir, name: &str) -> PathBuf {
    root.path().join(".yana-ai/chat-history").join(name)
}

fn answer(content: &str) -> AssistantTurn<'_> {
    AssistantTurn {
        provider: "ollama",
        model: "qwen3",
        content,
        input_tokens: 10,
        ..AssistantTurn::default()
    }
}

#[test]
fn a_conversation_comes_back_in_order() {
    let (_root, history) = project();
    let call = ToolCallRecord {
        id: "call_1".to_string(),
        name: "read_file".to_string(),
        arguments_json: r#"{"path":"a.txt"}"#.to_string(),
    };
    let result = ToolResultRecord {
        call_id: "call_1".to_string(),
        output: "file\u{0}contents\n".to_string(),
        is_error: false,
        denied: false,
    };
    history.append_user("s", "đọc a.txt\n").unwrap();
    history.append_tool_call("s", "p", "m", &call).unwrap();
    history.append_tool_result("s", &result).unwrap();
    history.append_assistant("s", &answer("hello")).unwrap();
    let loaded = history.load("s").unwrap();
    let messages = &loaded.messages;
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0], ChatMessage::text(Role::User, "đọc a.txt\n"));
    assert_eq!(messages[1].tool_call, Some(call));
    assert_eq!(messages[2].tool_result, Some(result));
    assert_eq!(messages[3], ChatMessage::text(Role::Assistant, "hello"));
    assert!(loaded.damaged_lines.is_empty() && loaded.lost_results == 0);

    // Replaced by itself, it is still the same.
    history.rewrite("s", "p", "m", messages).unwrap();
    assert_eq!(&history.load("s").unwrap().messages, messages);
    history.rewrite("s", "p", "m", &messages[..1]).unwrap();
    assert_eq!(history.load("s").unwrap().messages.len(), 1);
}

/// The exact shape of the original's files, in both directions.
#[test]
fn the_format_is_the_original_one() {
    let (root, history) = project();
    history.append_assistant("s", &answer("hi")).unwrap();
    let text = fs::read_to_string(file(&root, "s.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(&text).unwrap();
    let keys: Vec<&String> = line.as_object().unwrap().keys().collect();
    let expected = [
        "schema_version",
        "session_id",
        "id",
        "ts",
        "role",
        "content",
        "provider",
        "model",
        "input_tokens",
        "output_tokens",
        "duration_ms",
        "truncated",
    ];
    assert_eq!(keys, expected);
    assert_eq!(
        (&line["schema_version"], &line["role"]),
        (&"1.0".into(), &"assistant".into())
    );

    let old = concat!(
        r#"{"schema_version":"1.0","session_id":"o","id":"1","ts":"2026-08-11T00:00:00Z","role":"user","content":"old"}"#,
        "\n",
        r#"{"schema_version":"1.0","session_id":"o","id":"2","ts":"2026-08-11T00:00:01Z","role":"assistant","content":"","provider":"p","model":"m","input_tokens":0,"output_tokens":0,"duration_ms":1,"truncated":true,"error":"timeout"}"#,
        "\n",
    );
    fs::write(file(&root, "o.jsonl"), old).unwrap();
    let loaded = history.load("o").unwrap();
    assert_eq!(loaded.messages, [ChatMessage::text(Role::User, "old")]);
    assert!(
        loaded.damaged_lines.is_empty(),
        "the note of an error is not damage"
    );
}

#[test]
fn a_session_name_cannot_lead_out_of_the_folder() {
    let (root, history) = project();
    let outside = root.path().join("outside.jsonl");
    fs::write(&outside, "keep").unwrap();
    for name in ["../../outside", "", "a/b", ".."] {
        assert!(history.append_user(name, "x").is_err());
        assert!(history.load(name).is_err());
        assert!(history.delete(name).is_err());
        assert!(history.load_metadata(name).is_err());
        let mut metadata = SessionMetadata::new(name, "p", "m", None);
        assert!(history.save_metadata(&mut metadata).is_err());
        assert!(history.export_markdown(&metadata, &[]).is_err());
    }
    assert_eq!(fs::read_to_string(outside).unwrap(), "keep");
}

#[test]
fn looking_creates_nothing() {
    let (root, history) = project();
    assert!(history.load("s").is_err());
    assert!(history.recent(5).is_empty());
    assert!(history.load_workspace().is_err());
    history.delete("s").unwrap();
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn details_are_saved_renamed_and_deleted_with_the_session() {
    let (root, history) = project();
    let mut metadata = SessionMetadata::new("s", "ollama", "qwen3", Some("be brief".into()));
    history.save_metadata(&mut metadata).unwrap();
    assert_eq!(history.load_metadata("s").unwrap(), metadata);
    let long = format!("  {}  ", "é".repeat(100));
    assert_eq!(history.rename("s", &long).unwrap().title, "é".repeat(80));
    assert_eq!(history.load_metadata("s").unwrap().title, "é".repeat(80));
    assert!(history.rename("s", "  ").is_err());

    fs::copy(file(&root, "s.meta.json"), file(&root, "other.meta.json")).unwrap();
    assert!(history.load_metadata("other").is_err());

    history.append_user("s", "x").unwrap();
    history.delete("s").unwrap();
    assert!(history.load("s").is_err() && history.load_metadata("s").is_err());
}

#[test]
fn the_open_sessions_are_remembered() {
    let (_root, history) = project();
    let state = WorkspaceState {
        session_ids: vec!["a".to_string(), "b".to_string()],
        active_session_id: "b".to_string(),
    };
    history.save_workspace(&state).unwrap();
    assert_eq!(history.load_workspace().unwrap(), state);
}

#[test]
fn recent_sessions_are_listed_newest_first() {
    let (root, history) = project();
    for (index, session) in ["old", "new", "newest"].iter().enumerate() {
        history
            .append_user(session, &format!("question \u{1b}[2J {session}"))
            .unwrap();
        history.append_assistant(session, &answer("a")).unwrap();
        let changed = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000 + index as u64);
        let opened = fs::File::options()
            .append(true)
            .open(file(&root, &format!("{session}.jsonl")));
        opened.unwrap().set_modified(changed).unwrap();
    }
    fs::write(file(&root, "damaged.jsonl"), "{\n").unwrap();
    let mut metadata = SessionMetadata::new("new", "ollama", "qwen3", None);
    metadata.title = "A title\nof two lines".to_string();
    history.save_metadata(&mut metadata).unwrap();

    let recent = history.recent(2);
    let ids: Vec<&str> = recent.iter().map(|s| s.session_id.as_str()).collect();
    assert_eq!(ids, ["newest", "new"], "the damaged one takes no place");
    assert_eq!(recent[0].title, "question ?[2J newest");
    assert_eq!(recent[0].preview, "question ?[2J newest");
    assert_eq!(
        (recent[0].turn_count, recent[0].model.as_deref()),
        (2, Some("qwen3"))
    );
    assert_eq!(recent[1].title, "A title of two lines");
}

#[test]
fn a_title_is_the_start_of_the_question() {
    let long = "  Explain   the architecture of this repository and every subsystem  ";
    assert_eq!(
        derive_title(long),
        "Explain the architecture of this repositor…"
    );
    assert_eq!(derive_title(" \n "), "New conversation");
}

#[test]
fn an_export_has_what_was_said() {
    let (root, history) = project();
    let metadata = SessionMetadata::new("s", "ollama", "qwen3", None);
    let messages = [
        ChatMessage::text(Role::User, "question"),
        ChatMessage::text(Role::Assistant, ""),
        ChatMessage::text(Role::Assistant, "answer"),
    ];
    let path = history.export_markdown(&metadata, &messages).unwrap();
    assert!(path.ends_with(".yana-ai/exports/s.md"));
    let text = fs::read_to_string(root.path().join(".yana-ai/exports/s.md")).unwrap();
    assert!(text.starts_with("# New conversation\n"));
    assert!(text.ends_with("## You\n\nquestion\n\n## Yana\n\nanswer\n\n"));
}

#[test]
fn a_message_that_is_too_large_is_refused_and_the_rest_stays() {
    let (_root, history) = project();
    history.append_user("s", "first").unwrap();
    let error = history
        .append_user("s", &"x".repeat(MAX_LINE_BYTES))
        .unwrap_err();
    assert!(error.to_string().contains("was not saved"));
    assert_eq!(history.load("s").unwrap().messages.len(), 1);
}

#[cfg(unix)]
#[test]
fn conversations_are_private_and_no_link_is_followed() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let (root, history) = project();
    history.append_user("s", "a secret").unwrap();
    history
        .save_metadata(&mut SessionMetadata::new("s", "p", "m", None))
        .unwrap();
    for name in ["s.jsonl", "s.meta.json"] {
        let mode = fs::metadata(file(&root, name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
    let outside = root.path().join("outside");
    fs::write(&outside, "keep").unwrap();
    symlink(&outside, file(&root, "linked.jsonl")).unwrap();
    assert!(history.append_user("linked", "x").is_err());
    assert!(history.load("linked").is_err());
    assert_eq!(history.recent(9).len(), 1);
    assert_eq!(fs::read_to_string(outside).unwrap(), "keep");
}
