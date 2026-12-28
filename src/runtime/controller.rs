use super::receipt::ReceiptStore;
use super::{
    AuthorityDecision, AuthorityDenial, AuthorityLayer, RuntimeAuthority, RuntimeEvent,
    TurnOutcome, TurnRequest,
};
use crate::model::provider::{ChatMessage, ChatProvider, ChatUsage, Role};
use crate::model::tool::{StreamOutcome, ToolCall, ToolCallRecord, ToolResultRecord};
use chrono::{DateTime, Utc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

mod error;
mod execution;
mod stream;
pub use error::TurnError;
pub use execution::{ApprovedTool, ToolExecutor};
use stream::ProviderRound;

const DEFAULT_MAX_TOOL_ROUNDS: usize = 8;

#[derive(Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

pub struct TurnEngine {
    provider: Arc<dyn ChatProvider>,
    authority: Arc<dyn RuntimeAuthority>,
    executor: Arc<dyn ToolExecutor>,
    receipts: ReceiptStore,
    now: fn() -> DateTime<Utc>,
    max_tool_rounds: usize,
}

impl TurnEngine {
    pub fn new(
        provider: Arc<dyn ChatProvider>,
        authority: Arc<dyn RuntimeAuthority>,
        executor: Arc<dyn ToolExecutor>,
        receipts: ReceiptStore,
    ) -> Self {
        Self {
            provider,
            authority,
            executor,
            receipts,
            now: Utc::now,
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
        }
    }

    pub fn with_clock(mut self, now: fn() -> DateTime<Utc>) -> Self {
        self.now = now;
        self
    }

    /// Tighten the default ceiling. A resumed turn must supply its rounds
    /// already used through the same trusted client that owns the request.
    pub fn with_max_tool_rounds(mut self, limit: usize) -> Self {
        self.max_tool_rounds = limit.min(DEFAULT_MAX_TOOL_ROUNDS);
        self
    }

    pub fn run(
        &self,
        mut request: TurnRequest,
        cancellation: &CancellationToken,
        emit: &mut dyn FnMut(RuntimeEvent),
    ) -> Result<TurnOutcome, TurnError> {
        emit(RuntimeEvent::TurnStarted {
            context: request.context.clone(),
            provider: self.provider.name().into(),
            model: request.model.clone(),
        });
        if cancellation.is_cancelled() {
            return Ok(cancelled(String::new(), emit));
        }
        let preflight = self.authority.preflight_turn(&request.context);
        if cancellation.is_cancelled() {
            return Ok(cancelled(String::new(), emit));
        }
        preflight.map_err(|denial| authority_error(denial, emit))?;

        let mut results = Vec::new();
        let mut total = ChatUsage::default();
        let mut rounds = request.tool_rounds_completed;
        loop {
            let (reply, usage, outcome) = match self.provider_round(&request, cancellation, emit)? {
                ProviderRound::Complete(reply, usage, outcome) => (reply, usage, outcome),
                ProviderRound::Cancelled(partial) => return Ok(cancelled(partial, emit)),
            };
            add_usage(&mut total, usage);
            let cut_off = matches!(outcome, StreamOutcome::CutOffText);
            match outcome {
                StreamOutcome::Text | StreamOutcome::CutOffText => {
                    emit(RuntimeEvent::TurnCompleted {
                        tool_rounds: rounds,
                    });
                    return Ok(TurnOutcome::Completed {
                        message: reply,
                        cut_off,
                        usage: total,
                        tool_results: results,
                        continuation_messages: request.messages,
                        tool_rounds: rounds,
                    });
                }
                StreamOutcome::ToolCalls(calls) => {
                    let call = self.next_call(calls, rounds)?;
                    rounds += 1;
                    match self.run_tool_round(&mut request, cancellation, emit, call, &reply)? {
                        ToolRound::Result(result) => results.push(result),
                        ToolRound::Cancelled => return Ok(cancelled(reply, emit)),
                        ToolRound::Awaiting(call) => {
                            return Ok(TurnOutcome::AwaitingApproval {
                                call,
                                continuation_messages: request.messages,
                                usage: total,
                                tool_rounds: rounds,
                            });
                        }
                    }
                }
            }
        }
    }

    fn next_call(&self, mut calls: Vec<ToolCall>, rounds: usize) -> Result<ToolCall, TurnError> {
        if rounds >= self.max_tool_rounds {
            return Err(TurnError::ToolRoundLimit {
                limit: self.max_tool_rounds,
            });
        }
        if calls.len() != 1 {
            return Err(TurnError::MultipleToolCallsUnsupported { count: calls.len() });
        }
        calls
            .pop()
            .ok_or(TurnError::MultipleToolCallsUnsupported { count: 0 })
    }

    fn run_tool_round(
        &self,
        request: &mut TurnRequest,
        cancellation: &CancellationToken,
        emit: &mut dyn FnMut(RuntimeEvent),
        call: ToolCall,
        reply: &str,
    ) -> Result<ToolRound, TurnError> {
        if !reply.is_empty() {
            request
                .messages
                .push(ChatMessage::text(Role::Assistant, reply));
        }
        let mut message = ChatMessage::text(Role::Assistant, "");
        message.tool_call = Some(ToolCallRecord::from(call.clone()));
        request.messages.push(message);
        emit(RuntimeEvent::ToolRequested(call.clone()));
        if cancellation.is_cancelled() {
            return Ok(ToolRound::Cancelled);
        }
        let decision = if request.tools.iter().any(|tool| tool.name == call.name) {
            self.authority.authorize_tool(&request.context, &call)
        } else {
            AuthorityDecision::Deny(AuthorityDenial {
                authority: AuthorityLayer::YanaControlPlane,
                reason: "tool was not offered to the provider".into(),
                diagnostic: None,
            })
        };
        if cancellation.is_cancelled() {
            return Ok(ToolRound::Cancelled);
        }
        let decision = super::decision::narrow_by_intent(&request.context, &call, decision);
        let recorded = self.record_decision(&request.context, &call, &decision, emit)?;
        if cancellation.is_cancelled() {
            return Ok(ToolRound::Cancelled);
        }
        let result = match decision {
            AuthorityDecision::Allow { .. } => {
                let Some(result) =
                    self.invoke(&request.context, &call, recorded, cancellation, emit)?
                else {
                    return Ok(ToolRound::Cancelled);
                };
                result
            }
            AuthorityDecision::HumanApprovalRequired {
                authority,
                reason,
                diagnostic,
                ..
            } => {
                emit_diagnostic(diagnostic, emit);
                emit(RuntimeEvent::HumanApprovalRequired {
                    call: call.clone(),
                    authority,
                    reason,
                });
                return Ok(ToolRound::Awaiting(call));
            }
            AuthorityDecision::Deny(denial) => {
                emit_diagnostic(denial.diagnostic.clone(), emit);
                emit(RuntimeEvent::ToolDenied {
                    call_id: call.id.clone(),
                    reason: denial.reason.clone(),
                });
                denied_result(call.id, denial)
            }
        };
        emit(RuntimeEvent::ToolCompleted(result.clone()));
        push_tool_result(&mut request.messages, &result);
        Ok(ToolRound::Result(result))
    }
}

enum ToolRound {
    Result(ToolResultRecord),
    Cancelled,
    Awaiting(ToolCall),
}

fn add_usage(total: &mut ChatUsage, usage: ChatUsage) {
    total.input_tokens = total.input_tokens.saturating_add(usage.input_tokens);
    total.output_tokens = total.output_tokens.saturating_add(usage.output_tokens);
    total.cache_read_tokens = total
        .cache_read_tokens
        .saturating_add(usage.cache_read_tokens);
    total.cache_write_tokens = total
        .cache_write_tokens
        .saturating_add(usage.cache_write_tokens);
}

fn push_tool_result(messages: &mut Vec<ChatMessage>, result: &ToolResultRecord) {
    let mut message = ChatMessage::text(Role::User, "");
    message.tool_result = Some(result.clone());
    messages.push(message);
}

fn denied_result(call_id: String, denial: AuthorityDenial) -> ToolResultRecord {
    ToolResultRecord {
        call_id,
        output: format!(
            "{} denied capability: {}",
            denial.authority.label(),
            denial.reason
        ),
        is_error: true,
        denied: true,
    }
}

fn cancelled(partial: String, emit: &mut dyn FnMut(RuntimeEvent)) -> TurnOutcome {
    emit(RuntimeEvent::Cancelled {
        partial: partial.clone(),
    });
    TurnOutcome::Cancelled { partial }
}

fn authority_error(denial: AuthorityDenial, emit: &mut dyn FnMut(RuntimeEvent)) -> TurnError {
    emit_diagnostic(denial.diagnostic, emit);
    emit(RuntimeEvent::AuthorityDenied {
        authority: denial.authority,
        reason: denial.reason.clone(),
    });
    TurnError::AuthorityDenied {
        authority: denial.authority,
        reason: denial.reason,
    }
}

fn emit_diagnostic(diagnostic: Option<String>, emit: &mut dyn FnMut(RuntimeEvent)) {
    if let Some(message) = diagnostic {
        emit(RuntimeEvent::Diagnostic { message });
    }
}

#[cfg(all(test, unix))]
mod tests;
