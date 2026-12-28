use super::*;
use crate::capability::config_trust::ConfigKind;
use crate::capability::registry::testing;
use crate::runtime::{
    AuthorityDecision, RuntimeAuthority, SessionContext, TurnOrigin, YanaAuthorityChain,
};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

struct Fixture {
    _base: tempfile::TempDir,
    root: PathBuf,
    trust: PathBuf,
}

fn fixture() -> Fixture {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a.txt"), "one\n").unwrap();
    let trust = base.path().join("trust");
    Fixture {
        _base: base,
        root,
        trust,
    }
}

impl Fixture {
    fn halts(&self) -> HaltStore {
        HaltStore::in_trust_store(&self.trust).unwrap()
    }

    fn environment(&self) -> Arc<ChatEnvironment> {
        Arc::new(ChatEnvironment::new(self.halts(), true))
    }
}

fn context(root: &Path) -> TurnContext {
    TurnContext::new(
        SessionContext::new("session", root.into()),
        TurnOrigin::Terminal,
        true,
    )
}

fn call(name: &str, arguments: Value) -> ToolCall {
    ToolCall {
        id: "call".into(),
        name: name.into(),
        arguments_json: arguments.to_string(),
    }
}

fn overwrite() -> ToolCall {
    let arguments = json!({"path": "a.txt", "content": "two\n", "kind": "overwrite"});
    call("write_file", arguments)
}

fn shown(root: &Path, call: &ToolCall) -> Value {
    approval_preview::for_call(root, &call.name, &call.arguments_json).unwrap()
}

fn allowed(decision: &AuthorityDecision) -> bool {
    matches!(decision, AuthorityDecision::Allow { .. })
}

fn asks(decision: &AuthorityDecision) -> bool {
    matches!(decision, AuthorityDecision::HumanApprovalRequired { .. })
}

#[test]
fn looking_is_free_and_every_change_is_asked_about() {
    let fx = fixture();
    let chain = YanaAuthorityChain::new(fx.environment());
    let context = context(&fx.root);
    let decide = |name, arguments| chain.authorize_tool(&context, &call(name, arguments));
    assert!(allowed(&decide("read_file", json!({"path": "a.txt"}))));
    assert!(allowed(&decide("git_status", json!({}))));
    assert!(asks(&decide("run_command", json!({"command": "ls"}))));
    assert!(asks(&chain.authorize_tool(&context, &overwrite())));
    for name in ["mcp_call", "browser_fetch", "no_such_tool"] {
        let decision = decide(name, json!({}));
        assert!(matches!(decision, AuthorityDecision::Deny(_)), "{name}");
    }
}

#[test]
fn a_yes_is_for_one_call_of_one_turn_and_ends_with_the_answer() {
    let fx = fixture();
    let environment = fx.environment();
    let chain = YanaAuthorityChain::new(environment.clone());
    let (context, call) = (context(&fx.root), overwrite());
    assert!(!allowed(&chain.authorize_approved_tool(&context, &call)));

    let answer = environment
        .approve(&context, &call, shown(&fx.root, &call))
        .unwrap();
    assert!(allowed(&chain.authorize_approved_tool(&context, &call)));
    let mut other = call.clone();
    other.arguments_json = other.arguments_json.replace("two", "three");
    assert!(!allowed(&chain.authorize_approved_tool(&context, &other)));
    let next_turn = TurnContext::new(context.session.clone(), TurnOrigin::Terminal, true);
    assert!(!allowed(&chain.authorize_approved_tool(&next_turn, &call)));
    assert!(environment
        .approve(&context, &other, shown(&fx.root, &other))
        .is_err());

    drop(answer);
    assert!(!allowed(&chain.authorize_approved_tool(&context, &call)));
}

#[test]
fn a_yes_is_void_once_the_call_would_do_something_else() {
    let fx = fixture();
    let environment = fx.environment();
    let chain = YanaAuthorityChain::new(environment.clone());
    let (context, call) = (context(&fx.root), overwrite());
    let _answer = environment
        .approve(&context, &call, shown(&fx.root, &call))
        .unwrap();
    fs::write(fx.root.join("a.txt"), "changed meanwhile\n").unwrap();
    assert!(!allowed(&chain.authorize_approved_tool(&context, &call)));
}

#[test]
fn what_could_not_be_shown_or_was_not_asked_by_a_person_is_not_approved() {
    let fx = fixture();
    let environment = fx.environment();
    let context = context(&fx.root);
    let missing = call(
        "write_file",
        json!({"path": "b.txt", "content": "", "kind": "overwrite"}),
    );
    let preview = shown(&fx.root, &missing);
    assert!(preview.get("error").is_some());
    assert!(environment.approve(&context, &missing, preview).is_err());
    let agent = context.for_subagent("helper");
    let preview = shown(&fx.root, &overwrite());
    assert!(environment.approve(&agent, &overwrite(), preview).is_err());
}

#[test]
fn a_stop_or_plan_mode_overrules_a_yes() {
    let fx = fixture();
    let (context, call) = (context(&fx.root), overwrite());
    let planning = Arc::new(ChatEnvironment::new(fx.halts(), true).in_plan_mode(true));
    let _planned = planning
        .approve(&context, &call, shown(&fx.root, &call))
        .unwrap();
    let chain = YanaAuthorityChain::new(planning.clone());
    assert!(!allowed(&chain.authorize_approved_tool(&context, &call)));
    let looking = ToolCall {
        name: "read_file".into(),
        arguments_json: json!({"path": "a.txt"}).to_string(),
        ..call.clone()
    };
    assert!(allowed(&chain.authorize_tool(&context, &looking)));

    let environment = fx.environment();
    let _answer = environment
        .approve(&context, &call, shown(&fx.root, &call))
        .unwrap();
    fx.halts()
        .engage(&fx.root, "tam", "test", chrono::Utc::now())
        .unwrap();
    let chain = YanaAuthorityChain::new(environment.clone());
    assert!(!allowed(&chain.authorize_approved_tool(&context, &call)));
    assert!(!allowed(&chain.authorize_tool(&context, &looking)));
}

#[test]
fn a_search_is_asked_about_each_time_and_only_to_the_address_shown() {
    let config = r#"{"endpoint":"https://search.example/q"}"#;
    let (base, root) = testing::project_with(ConfigKind::WebSearch, config);
    let halts = HaltStore::in_trust_store(&base.path().join("trust")).unwrap();
    let environment = Arc::new(ChatEnvironment::new(halts, true));
    let chain = YanaAuthorityChain::new(environment.clone());
    let (context, search) = (context(&root), call("web_search", json!({"query": "rust"})));
    let denied = chain.authorize_tool(&context, &search);
    assert!(matches!(denied, AuthorityDecision::Deny(_)));

    testing::confirm_search(&root);
    assert!(asks(&chain.authorize_tool(&context, &search)));
    let _answer = environment
        .approve(&context, &search, shown(&root, &search))
        .unwrap();
    assert!(allowed(&chain.authorize_approved_tool(&context, &search)));
    let elsewhere = config.replace("search.example", "other.example");
    fs::write(root.join(".yana-ai/web-search.json"), elsewhere).unwrap();
    testing::confirm_search(&root);
    assert!(!allowed(&chain.authorize_approved_tool(&context, &search)));
    // An agent's own search is never covered by a lease.
    let agent = context.for_subagent("helper");
    let denied = chain.authorize_tool(&agent, &search);
    assert!(matches!(denied, AuthorityDecision::Deny(_)));
}
