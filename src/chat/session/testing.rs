//! A project, and a provider that follows a script and remembers what it was sent.

use super::*;
use crate::model::provider::{ChatProvider, ChatUsage, Role};
use crate::model::provider_error::{ProviderError, ProviderErrorKind};
use crate::model::tool::StreamOutcome;
use crate::runtime::receipt::tests::test_store;
use crate::runtime::{HaltStore, LevelStore};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

pub(super) enum Turn {
    Says(&'static str),
    /// Reaches the length limit.
    RunsOut(&'static str),
    Calls(&'static str, Value),
    /// Says a part and fails.
    Breaks(&'static str),
    /// Says a part, is cancelled, and goes on.
    IsStopped(&'static str, CancellationToken),
}

pub(super) struct Script {
    turns: Mutex<VecDeque<Turn>>,
    pub sent: Mutex<Vec<Vec<ChatMessage>>>,
    pub offered: Mutex<Vec<&'static str>>,
}

impl ChatProvider for Script {
    fn name(&self) -> &str {
        "stand-in"
    }
    fn default_model(&self) -> &str {
        "m"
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
        tools: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> anyhow::Result<()>,
    ) -> anyhow::Result<(ChatUsage, StreamOutcome)> {
        let mut sent = self.sent.lock().unwrap();
        sent.push(messages.to_vec());
        *self.offered.lock().unwrap() = tools.iter().map(|tool| tool.name).collect();
        let usage = ChatUsage {
            input_tokens: 7,
            ..ChatUsage::default()
        };
        match self.turns.lock().unwrap().pop_front().unwrap() {
            Turn::Says(text) => on_chunk(text)?,
            Turn::RunsOut(text) => {
                on_chunk(text)?;
                return Ok((usage, StreamOutcome::CutOffText));
            }
            Turn::Calls(name, arguments) => {
                let call = ToolCall {
                    id: format!("call-{}", sent.len()),
                    name: name.into(),
                    arguments_json: arguments.to_string(),
                };
                return Ok((usage, StreamOutcome::ToolCalls(vec![call])));
            }
            Turn::Breaks(text) => {
                on_chunk(text)?;
                return Err(broken().into());
            }
            Turn::IsStopped(text, cancel) => {
                on_chunk(text)?;
                cancel.cancel();
                on_chunk("never seen")?;
            }
        }
        Ok((usage, StreamOutcome::Text))
    }
}

fn broken() -> ProviderError {
    let error = ProviderError::from_http("stand-in", 503, "", None);
    assert_ne!(error.kind, ProviderErrorKind::Auth);
    error
}

pub(super) struct Place {
    pub base: tempfile::TempDir,
    pub root: PathBuf,
}

pub(super) fn place() -> Place {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a.txt"), "one\n").unwrap();
    Place { base, root }
}

impl Place {
    pub fn halts(&self) -> HaltStore {
        HaltStore::in_trust_store(&self.base.path().join("trust")).unwrap()
    }

    pub fn levels(&self) -> LevelStore {
        LevelStore::in_trust_store(&self.base.path().join("trust")).unwrap()
    }

    pub fn setup(&self, turns: Vec<Turn>) -> (Setup, Arc<Script>) {
        let script = Arc::new(Script {
            turns: Mutex::new(turns.into()),
            sent: Mutex::default(),
            offered: Mutex::default(),
        });
        // The test key can be made only once in a folder.
        let state = tempfile::tempdir_in(self.base.path()).unwrap().keep();
        let setup = Setup {
            root: self.root.clone(),
            session_id: "s".into(),
            provider: script.clone(),
            model: "m".into(),
            api_key: None,
            plan_mode: false,
            person_present: true,
            keep: true,
            halts: self.halts(),
            // Remembered answers are kept in the person's own folder: no test looks there.
            levels: None,
            receipts: test_store(&state),
        };
        (setup, script)
    }

    pub fn open(&self, turns: Vec<Turn>) -> (ChatSession, Arc<Script>) {
        let (setup, script) = self.setup(turns);
        (ChatSession::open(setup, Vec::new()), script)
    }

    pub fn text(&self) -> String {
        fs::read_to_string(self.root.join("a.txt")).unwrap()
    }

    /// The conversation on disk, which must always be the one in memory.
    pub fn saved(&self, session: &ChatSession) -> Vec<String> {
        let loaded = History::new(&self.root).load("s").unwrap();
        assert_eq!(loaded.messages, session.messages());
        assert!(loaded.damaged_lines.is_empty() && loaded.lost_results == 0);
        shape(&loaded.messages)
    }
}

/// `>` a person, `<` the model, `?` a call, `=` its result and `x` a refused or failed one.
pub(super) fn shape(messages: &[ChatMessage]) -> Vec<String> {
    let shape = |message: &ChatMessage| match (&message.tool_call, &message.tool_result) {
        (Some(call), _) => format!("?{}", call.name),
        (_, Some(result)) if result.is_error => format!("x{}", result.output),
        (_, Some(result)) => format!("={}", result.output),
        _ if message.role == Role::User => format!(">{}", message.content),
        _ => format!("<{}", message.content),
    };
    messages.iter().map(shape).collect()
}

pub(super) fn question(step: Step) -> Question {
    match step {
        Step::Question(question) => *question,
        other => panic!("nothing was asked: {other:?}"),
    }
}

pub(super) fn answered(step: Step) -> String {
    match step {
        Step::Answered(text) => text,
        other => panic!("not answered: {other:?}"),
    }
}
