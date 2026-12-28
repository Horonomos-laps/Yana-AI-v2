//! One conversation, for any client: it takes what a person says, runs the turn, keeps every
//! message, and stops to ask when a call needs approval.
//!
//! The client decides which provider, model and key are used, and whether a person is there. It
//! shows the events and each `Question`, and brings back the answer.

mod question;
mod record;

pub use question::{Question, Step};

use super::approval_preview;
use super::environment::ChatEnvironment;
use super::executor::ChatExecutor;
use super::history::History;
use super::tools::{catalog, plan_mode_catalog};
use crate::model::credential_pool::Secret;
use crate::model::provider::{ChatMessage, ChatProvider};
use crate::model::tool::{ToolCall, ToolResultRecord, ToolSpec};
use crate::runtime::receipt::ReceiptStore;
use crate::runtime::{
    CancellationToken, HaltStore, RuntimeEvent, SessionContext, TurnContext, TurnEngine, TurnError,
    TurnOrigin, TurnOutcome, TurnRequest, YanaAuthorityChain,
};
use anyhow::{ensure, Result};
use question::Waiting;
use record::{details, Record};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

pub struct Setup {
    pub root: PathBuf,
    pub session_id: String,
    pub provider: Arc<dyn ChatProvider>,
    pub model: String,
    pub api_key: Option<Secret>,
    /// The model may look, and nothing that changes something exists.
    pub plan_mode: bool,
    /// Only true when someone is at the client who can see a question and answer it. Without a
    /// person, every call that needs approval is refused and the model is told.
    pub person_present: bool,
    /// Whether the conversation is saved in the project.
    pub keep: bool,
    pub halts: HaltStore,
    pub receipts: ReceiptStore,
}

pub struct ChatSession {
    engine: TurnEngine,
    environment: Arc<ChatEnvironment>,
    record: Record,
    context: SessionContext,
    model: String,
    api_key: Option<Secret>,
    plan_mode: bool,
    person_present: bool,
    tools_supported: bool,
    waiting: Option<Waiting>,
}

type OnEvent<'a> = &'a mut dyn FnMut(&RuntimeEvent);

impl ChatSession {
    /// `earlier` is the conversation so far, as `History` loaded it.
    pub fn open(setup: Setup, earlier: Vec<ChatMessage>) -> Self {
        let details = details(&setup, &earlier);
        let tools_supported = setup.provider.supports_tool_calling();
        let environment = ChatEnvironment::new(setup.halts, setup.person_present);
        let environment = Arc::new(environment.in_plan_mode(setup.plan_mode));
        let history = setup.keep.then(|| History::new(&setup.root));
        let record = Record::new(history, details, earlier);
        Self {
            engine: TurnEngine::new(
                setup.provider,
                Arc::new(YanaAuthorityChain::new(environment.clone())),
                Arc::new(ChatExecutor::default()),
                setup.receipts,
            ),
            environment,
            record,
            context: SessionContext::new(setup.session_id, setup.root),
            model: setup.model,
            api_key: setup.api_key,
            plan_mode: setup.plan_mode,
            person_present: setup.person_present,
            tools_supported,
            waiting: None,
        }
    }

    pub fn messages(&self) -> &[ChatMessage] {
        self.record.messages()
    }

    /// A question that was not answered counts as a no. After an error the conversation can go
    /// on; what was said and done until then is kept.
    pub fn say(
        &mut self,
        text: &str,
        cancel: &CancellationToken,
        on_event: OnEvent<'_>,
    ) -> Result<Step> {
        ensure!(!text.trim().is_empty(), "there is nothing to send");
        if let Some(waiting) = self.waiting.take() {
            self.refuse(&waiting.call, "the person did not answer", on_event);
        }
        // Nothing is sent that could not be saved.
        self.record.user(text)?;
        let context = TurnContext::new(
            self.context.clone(),
            TurnOrigin::Terminal,
            self.person_present,
        );
        self.go_on(context, 0, cancel, on_event)
    }

    /// The person's answer to exactly the call and preview in `question`.
    pub fn answer(
        &mut self,
        question: Question,
        yes: bool,
        cancel: &CancellationToken,
        on_event: OnEvent<'_>,
    ) -> Result<Step> {
        let asked = self.waiting.take_if(|waiting| {
            waiting.context.turn_id == question.turn_id && waiting.call == question.call
        });
        let Some(waiting) = asked else {
            anyhow::bail!("this question is not waiting for an answer any more");
        };
        if !yes {
            self.refuse(&waiting.call, "the person said no", on_event);
        } else if !self.run_approved(&waiting, question.preview, cancel, on_event)? {
            return Ok(Step::Cancelled);
        }
        self.go_on(waiting.context, waiting.rounds, cancel, on_event)
    }

    /// `false` when it was cancelled before it ran.
    fn run_approved(
        &mut self,
        waiting: &Waiting,
        shown: Value,
        cancel: &CancellationToken,
        on_event: OnEvent<'_>,
    ) -> Result<bool> {
        let Waiting { context, call, .. } = waiting;
        let environment = self.environment.clone();
        let approval = match environment.approve(context, call, shown) {
            Ok(approval) => approval,
            Err(reason) => {
                self.refuse(call, &reason, on_event);
                return Ok(true);
            }
        };
        let record = &mut self.record;
        let ran = self
            .engine
            .execute_approved_tool(context, call, cancel, &mut |event| {
                pass_on(record, &event, on_event)
            });
        drop(approval);
        match ran {
            Ok(Some(_)) => Ok(true),
            Ok(None) => {
                self.record.close("stopped by the person; it did not run");
                Ok(false)
            }
            Err(TurnError::AuthorityDenied { reason, .. }) => {
                let reason = format!(
                    "{reason}. What it would do may have changed after the person was asked"
                );
                self.refuse(call, &reason, on_event);
                Ok(true)
            }
            Err(error) => Err(self.failed(error)),
        }
    }

    fn go_on(
        &mut self,
        context: TurnContext,
        mut rounds: usize,
        cancel: &CancellationToken,
        on_event: OnEvent<'_>,
    ) -> Result<Step> {
        loop {
            let request = self.request(&context, rounds);
            let record = &mut self.record;
            let outcome = self
                .engine
                .run(request, cancel, &mut |event| {
                    pass_on(record, &event, on_event)
                })
                .map_err(|error| self.failed(error))?;
            let (call, tool_rounds) = match outcome {
                TurnOutcome::Completed { message, .. } => return Ok(Step::Answered(message)),
                TurnOutcome::Cancelled { .. } => {
                    self.record.close("stopped by the person; it did not run");
                    return Ok(Step::Cancelled);
                }
                TurnOutcome::AwaitingApproval {
                    call, tool_rounds, ..
                } => (call, tool_rounds),
            };
            rounds = tool_rounds;
            match self.preview(&call) {
                Ok(preview) => {
                    let question = Question {
                        turn_id: context.turn_id.clone(),
                        call: call.clone(),
                        preview,
                    };
                    self.waiting = Some(Waiting {
                        context,
                        call,
                        rounds,
                    });
                    return Ok(Step::Question(Box::new(question)));
                }
                // The model can correct the call. The limit on rounds ends this.
                Err(reason) => self.refuse(&call, &reason, on_event),
            }
        }
    }

    fn request(&self, context: &TurnContext, rounds: usize) -> TurnRequest {
        let request = TurnRequest::new(
            context.clone(),
            self.model.clone(),
            self.messages().to_vec(),
        )
        .with_tools(self.tools())
        .with_tool_rounds_completed(rounds);
        match &self.api_key {
            Some(key) => request.with_api_key(key.expose()),
            None => request,
        }
    }

    fn tools(&self) -> Vec<ToolSpec> {
        if !self.tools_supported {
            return Vec::new();
        }
        let tools = catalog(&self.context.repo_root);
        match self.plan_mode {
            true => plan_mode_catalog(tools),
            false => tools,
        }
    }

    /// Nobody is asked about what cannot be shown.
    fn preview(&self, call: &ToolCall) -> Result<Value, String> {
        let root = &self.context.repo_root;
        let preview = approval_preview::for_call(root, &call.name, &call.arguments_json)
            .ok_or("this call cannot be shown to a person")?;
        match preview.get("error") {
            Some(error) => Err(error.as_str().unwrap_or("it cannot be shown").to_string()),
            None => Ok(preview),
        }
    }

    fn refuse(&mut self, call: &ToolCall, reason: &str, on_event: OnEvent<'_>) {
        let result = ToolResultRecord {
            call_id: call.id.clone(),
            output: format!("{} was not run: {reason}", call.name),
            is_error: true,
            denied: true,
        };
        let event = RuntimeEvent::ToolCompleted(result);
        pass_on(&mut self.record, &event, on_event);
    }

    /// Every service refuses a conversation in which a call has no result.
    fn failed(&mut self, error: TurnError) -> anyhow::Error {
        self.record.close(&format!(
            "interrupted: {error}. Do not assume that it succeeded or failed"
        ));
        error.into()
    }
}

/// The record comes first: a client may take long to show an event, or end.
fn pass_on(record: &mut Record, event: &RuntimeEvent, on_event: OnEvent<'_>) {
    let unsaved = record.take(event);
    on_event(event);
    if let Some(message) = unsaved {
        on_event(&RuntimeEvent::Diagnostic { message });
    }
}

#[cfg(all(test, unix))]
mod failure_tests;
#[cfg(all(test, unix))]
mod testing;
#[cfg(all(test, unix))]
mod tests;
