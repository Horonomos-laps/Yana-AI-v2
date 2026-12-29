use super::*;
use crate::chat::approval_preview;
use crate::chat::environment::ChatEnvironment;
use crate::chat::tools::catalog;
use crate::model::provider::{ChatMessage, ChatProvider, ChatUsage, Role};
use crate::model::tool::{StreamOutcome, ToolSpec};
use crate::runtime::{
    CancellationToken, HaltStore, SessionContext, TurnContext, TurnEngine, TurnOrigin, TurnOutcome,
    TurnRequest, YanaAuthorityChain,
};
use serde_json::{json, Value};
use std::fs;
use std::sync::Arc;

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("a.txt"), "one\n").unwrap();
    root
}

fn call(name: &str, arguments: Value) -> ToolCall {
    ToolCall {
        id: "call-1".into(),
        name: name.into(),
        arguments_json: arguments.to_string(),
    }
}

fn run(root: &Path, name: &str, arguments: Value) -> Result<Done, String> {
    ChatExecutor::default().run(root, "session", &call(name, arguments), &|| false)
}

#[test]
fn every_offered_tool_can_be_run() {
    let root = project();
    for tool in catalog(root.path()) {
        if let Err(error) = run(root.path(), tool.name, json!({})) {
            assert!(!error.contains("no such tool"), "{}", tool.name);
        }
    }
    assert!(run(root.path(), "mcp_call", json!({})).is_err());
}

#[test]
fn looking_works_with_and_without_the_optional_arguments() {
    let root = project();
    let output = |name, arguments| run(root.path(), name, arguments).unwrap().output;
    assert_eq!(output("read_file", json!({"path": "a.txt"})), "one\n");
    assert!(output("repo_tree", json!({})).contains("a.txt"));
    assert!(output("repo_tree", json!({"path": "", "depth": 1})).contains("a.txt"));
    assert!(output("search_code", json!({"query": "ONE"})).contains("a.txt"));
    let odd = run(
        root.path(),
        "read_file",
        json!({"path": "a.txt", "lines": 5}),
    );
    assert!(odd.unwrap_err().contains("not usable"));
}

#[test]
fn a_command_says_how_it_ended_before_what_it_printed() {
    let root = project();
    let command = |line: &str| run(root.path(), "run_command", json!({"command": line})).unwrap();
    let fine = command("cat a.txt");
    assert_eq!(fine.output, "exit code 0\nstdout:\none\n");
    assert!(!fine.failed);
    let failed = command("cat missing.txt");
    assert!(failed.failed && failed.output.starts_with("exit code 1\nstderr:\n"));

    let argv = json!({"command": "sleep 20"});
    let short = ChatExecutor::with_command_timeout(Duration::from_millis(300));
    let sleep = call("run_command", argv);
    let late = short.run(root.path(), "s", &sleep, &|| false).unwrap();
    assert!(late.failed && late.output.starts_with("stopped at the time limit"));
    let stopped = short.run(root.path(), "s", &sleep, &|| true).unwrap();
    assert!(stopped.failed && stopped.output.starts_with("stopped by the person"));
}

/// Asks for one change, then answers with what the tool said.
struct Scripted;

impl ChatProvider for Scripted {
    fn name(&self) -> &str {
        "stand-in"
    }
    fn default_model(&self) -> &str {
        "stand-in"
    }
    fn requires_key(&self) -> bool {
        false
    }
    fn env_var(&self) -> &str {
        ""
    }
    fn stream_chat(
        &self,
        _: Option<&str>,
        _: &str,
        _: Option<&str>,
        messages: &[ChatMessage],
        _: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> anyhow::Result<()>,
    ) -> anyhow::Result<(ChatUsage, StreamOutcome)> {
        if let Some(result) = messages.last().and_then(|last| last.tool_result.as_ref()) {
            on_chunk(&result.output)?;
            return Ok((ChatUsage::default(), StreamOutcome::Text));
        }
        let edit = json!({"path": "a.txt", "edits": [{"old": "one", "new": "two"}]});
        let calls = vec![call("patch_file", edit)];
        Ok((ChatUsage::default(), StreamOutcome::ToolCalls(calls)))
    }
}

/// The whole way: the model asks, the turn waits, the person sees the change and says yes, the
/// file is changed, and the model goes on with the result.
#[test]
fn an_approved_change_is_made_and_the_turn_goes_on() {
    let (root, state) = (project(), tempfile::tempdir().unwrap());
    let halts = HaltStore::in_trust_store(&state.path().join("trust")).unwrap();
    let environment = Arc::new(ChatEnvironment::new(halts, true));
    let engine = TurnEngine::new(
        Arc::new(Scripted),
        Arc::new(YanaAuthorityChain::new(environment.clone())),
        Arc::new(ChatExecutor::default()),
        crate::runtime::receipt::tests::test_store(state.path()),
    );
    let context = TurnContext::new(
        SessionContext::new("session", root.path().into()),
        TurnOrigin::Terminal,
        true,
    );
    let (token, mut events) = (CancellationToken::default(), Vec::new());
    let mut emit = |event| events.push(event);
    let ask = |messages| {
        TurnRequest::new(context.clone(), "stand-in", messages).with_tools(catalog(root.path()))
    };
    let first = ask(vec![ChatMessage::text(Role::User, "please")]);
    let outcome = engine.run(first, &token, &mut emit).unwrap();
    let TurnOutcome::AwaitingApproval {
        call,
        mut continuation_messages,
        ..
    } = outcome
    else {
        panic!("the change was not asked about: {outcome:?}");
    };
    let read = || fs::read_to_string(root.path().join("a.txt")).unwrap();
    assert_eq!(read(), "one\n");

    let shown = approval_preview::for_call(root.path(), &call.name, &call.arguments_json).unwrap();
    let answer = environment.approve(&context, &call, shown).unwrap();
    let result = engine
        .execute_approved_tool(&context, &call, &token, &mut emit)
        .unwrap()
        .unwrap();
    drop(answer);
    assert!(!result.is_error, "{}", result.output);
    assert_eq!(read(), "two\n");

    let mut message = ChatMessage::text(Role::User, "");
    message.tool_result = Some(result);
    continuation_messages.push(message);
    let outcome = engine
        .run(ask(continuation_messages), &token, &mut emit)
        .unwrap();
    assert!(
        matches!(&outcome, TurnOutcome::Completed { message, .. } if message.starts_with("wrote a.txt")),
        "{outcome:?}"
    );
}
