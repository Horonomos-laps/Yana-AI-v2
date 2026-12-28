use super::*;
use crate::model::credential_pool::SystemClock;
use crate::model::failover::{FailoverPolicy, FailoverProvider};
use crate::model::tool::ToolSpec;
use crate::runtime::receipt::{ExecutionOutcome, ExecutionReceipt};
use crate::runtime::{SessionContext, TurnContext, TurnOrigin};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use tempfile::TempDir;

#[derive(Clone, Copy)]
enum Mode {
    OneTool,
    RepeatTool,
    Reply,
    LongReply,
    IgnoreCallbackError,
}

struct Provider {
    mode: Mode,
    calls: AtomicUsize,
}

impl ChatProvider for Provider {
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
        _: &[ChatMessage],
        _: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> anyhow::Result<()>,
    ) -> anyhow::Result<(ChatUsage, StreamOutcome)> {
        let n = self.calls.fetch_add(1, Ordering::Relaxed);
        let usage = ChatUsage {
            cache_read_tokens: 2,
            cache_write_tokens: 3,
            ..ChatUsage::default()
        };
        let call = ToolCall {
            id: format!("call-{n}"),
            name: "sample".into(),
            arguments_json: "{}".into(),
        };
        match self.mode {
            Mode::OneTool if n == 0 => Ok((usage, StreamOutcome::ToolCalls(vec![call]))),
            Mode::RepeatTool => Ok((usage, StreamOutcome::ToolCalls(vec![call]))),
            Mode::IgnoreCallbackError => {
                assert!(on_chunk("partial").is_err());
                assert!(on_chunk("discarded").is_err());
                Ok((usage, StreamOutcome::ToolCalls(vec![call])))
            }
            _ => {
                on_chunk("partial")?;
                on_chunk(" complete")?;
                let outcome = match self.mode {
                    Mode::LongReply => StreamOutcome::CutOffText,
                    _ => StreamOutcome::Text,
                };
                Ok((usage, outcome))
            }
        }
    }
}

struct Authority {
    decision: AuthorityDecision,
    turn_denial: Option<AuthorityDenial>,
    calls: AtomicUsize,
    cancel: Option<CancellationToken>,
}

impl RuntimeAuthority for Authority {
    fn preflight_turn(&self, _: &TurnContext) -> Result<(), AuthorityDenial> {
        self.turn_denial.clone().map_or(Ok(()), Err)
    }

    fn authorize_tool(&self, _: &TurnContext, _: &ToolCall) -> AuthorityDecision {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        self.decision.clone()
    }
}

struct Executor {
    calls: AtomicUsize,
    break_completion: bool,
}

impl ToolExecutor for Executor {
    fn execute_approved(&self, approved: ApprovedTool<'_>) -> ToolResultRecord {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let path = execution_log(&approved.context().session.repo_root);
        let lines = fs::read_to_string(&path).unwrap();
        let latest: ExecutionReceipt = serde_json::from_str(lines.lines().last().unwrap()).unwrap();
        assert_eq!(latest.outcome, ExecutionOutcome::Started);
        assert!(latest.sig.is_some());
        if self.break_completion {
            fs::rename(&path, path.with_extension("backup")).unwrap();
            fs::create_dir(&path).unwrap();
        }
        ToolResultRecord {
            call_id: approved.call().id.clone(),
            output: "tool output".into(),
            is_error: false,
            denied: false,
        }
    }
}

struct Fixture {
    root: TempDir,
    _state: TempDir,
    provider: Arc<Provider>,
    authority: Arc<Authority>,
    executor: Arc<Executor>,
    engine: TurnEngine,
}

fn execution_log(root: &Path) -> PathBuf {
    root.join(".yana-ai/execution-receipts.jsonl")
}

fn denial() -> AuthorityDenial {
    AuthorityDenial {
        authority: AuthorityLayer::GiamThi,
        reason: "stand-in denial".into(),
        diagnostic: None,
    }
}

fn allow() -> AuthorityDecision {
    AuthorityDecision::Allow {
        capability: "test.sample".into(),
        lease_id: None,
    }
}

impl Fixture {
    fn new(mode: Mode, decision: AuthorityDecision) -> Self {
        Self::configured(mode, decision, None, None, false, false)
    }

    fn configured(
        mode: Mode,
        decision: AuthorityDecision,
        turn_denial: Option<AuthorityDenial>,
        cancel: Option<CancellationToken>,
        break_completion: bool,
        failover: bool,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let provider = Arc::new(Provider {
            mode,
            calls: AtomicUsize::new(0),
        });
        let authority = Arc::new(Authority {
            decision,
            turn_denial,
            calls: AtomicUsize::new(0),
            cancel,
        });
        let executor = Arc::new(Executor {
            calls: AtomicUsize::new(0),
            break_completion,
        });
        let route: Arc<dyn ChatProvider> = if failover {
            Arc::new(FailoverProvider::new(
                provider.clone(),
                vec![],
                FailoverPolicy::default(),
                Arc::new(SystemClock),
                |_| panic!("no waits in tests"),
            ))
        } else {
            provider.clone()
        };
        let engine = TurnEngine::new(
            route,
            authority.clone(),
            executor.clone(),
            crate::runtime::receipt::tests::test_store(state.path()),
        )
        .with_clock(|| DateTime::UNIX_EPOCH);
        Self {
            root,
            _state: state,
            provider,
            authority,
            executor,
            engine,
        }
    }

    fn request(&self) -> TurnRequest {
        let context = TurnContext::new(
            SessionContext::new("session", self.root.path().into()),
            TurnOrigin::Terminal,
            true,
        );
        TurnRequest::new(
            context,
            "model",
            vec![ChatMessage::text(Role::User, "test")],
        )
        .with_tools(vec![ToolSpec {
            name: "sample",
            description: "stand-in tool",
            parameters_schema: serde_json::json!({}),
        }])
    }

    fn runs(&self) -> usize {
        self.executor.calls.load(Ordering::Relaxed)
    }

    fn executions(&self) -> Vec<ExecutionReceipt> {
        fs::read_to_string(execution_log(self.root.path()))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn run(&self) -> Result<TurnOutcome, TurnError> {
        self.engine
            .run(self.request(), &CancellationToken::default(), &mut |_| {})
    }
}

mod cancellation;
mod lifecycle;
