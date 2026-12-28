use super::{authority_error, CancellationToken, TurnEngine, TurnError};
use crate::model::tool::{ToolCall, ToolResultRecord};
use crate::runtime::receipt::RecordedDecision;
use crate::runtime::{AuthorityDecision, AuthorityDenial, RuntimeEvent, TurnContext};

/// The only input to an executor is proof that the exact call has a signed
/// decision and a signed execution start record.
pub trait ToolExecutor: Send + Sync {
    fn execute_approved(&self, approved: ApprovedTool<'_>) -> ToolResultRecord;
}

pub struct ApprovedTool<'a> {
    context: &'a TurnContext,
    call: &'a ToolCall,
    cancellation: &'a CancellationToken,
}

impl<'a> ApprovedTool<'a> {
    pub fn context(&self) -> &'a TurnContext {
        self.context
    }

    pub fn call(&self) -> &'a ToolCall {
        self.call
    }

    /// For a tool that takes long: to stop early when the person cancels the turn.
    pub fn cancellation(&self) -> &'a CancellationToken {
        self.cancellation
    }
}

impl TurnEngine {
    /// For trusted clients submitting a live human decision. Authority still
    /// checks the exact call and may decline or ask again.
    pub fn execute_approved_tool(
        &self,
        context: &TurnContext,
        call: &ToolCall,
        cancellation: &CancellationToken,
        emit: &mut dyn FnMut(RuntimeEvent),
    ) -> Result<Option<ToolResultRecord>, TurnError> {
        if cancellation.is_cancelled() {
            return Ok(None);
        }
        let preflight = self.authority.preflight_turn(context);
        if cancellation.is_cancelled() {
            return Ok(None);
        }
        preflight.map_err(|denial| authority_error(denial, emit))?;
        let decision = self.authority.authorize_approved_tool(context, call);
        if cancellation.is_cancelled() {
            return Ok(None);
        }
        let decision = crate::runtime::decision::narrow_by_intent(context, call, decision);
        let recorded = self.record_decision(context, call, &decision, emit)?;
        match decision {
            AuthorityDecision::Allow { .. } => {
                let result = self.invoke(context, call, recorded, cancellation, emit)?;
                if let Some(result) = &result {
                    emit(RuntimeEvent::ToolCompleted(result.clone()));
                }
                Ok(result)
            }
            AuthorityDecision::Deny(denial) => Err(authority_error(denial, emit)),
            AuthorityDecision::HumanApprovalRequired {
                authority,
                reason,
                diagnostic,
                ..
            } => Err(authority_error(
                AuthorityDenial {
                    authority,
                    reason,
                    diagnostic,
                },
                emit,
            )),
        }
    }

    pub(super) fn record_decision(
        &self,
        context: &TurnContext,
        call: &ToolCall,
        decision: &AuthorityDecision,
        emit: &mut dyn FnMut(RuntimeEvent),
    ) -> Result<RecordedDecision, TurnError> {
        let recorded = self
            .receipts
            .record_decision(context, call, decision, (self.now)())
            .map_err(|error| TurnError::DecisionReceiptFailed(format!("{error:#}")))?;
        if let AuthorityDecision::HumanApprovalRequired {
            shadow: Some(shadow),
            ..
        } = decision
        {
            if let Err(error) =
                shadow.record(&context.session.repo_root, recorded.id(), (self.now)())
            {
                emit(RuntimeEvent::Diagnostic {
                    message: format!("could not record the shadow level: {error:#}"),
                });
            }
        }
        Ok(recorded)
    }

    pub(super) fn invoke(
        &self,
        context: &TurnContext,
        call: &ToolCall,
        recorded: RecordedDecision,
        cancellation: &CancellationToken,
        emit: &mut dyn FnMut(RuntimeEvent),
    ) -> Result<Option<ToolResultRecord>, TurnError> {
        if cancellation.is_cancelled() {
            return Ok(None);
        }
        let ticket = self
            .receipts
            .start(recorded, call, (self.now)())
            .map_err(|error| receipt_error(error, false))?;
        if !cancellation.is_cancelled() {
            emit(RuntimeEvent::ToolApproved {
                call_id: call.id.clone(),
            });
        }
        if !cancellation.is_cancelled() {
            emit(RuntimeEvent::ToolStarted {
                call_id: call.id.clone(),
            });
        }
        // This is the start boundary. Cancellation after it stops the next
        // round, while this invocation still gets a signed completion.
        let result = if cancellation.is_cancelled() {
            None
        } else {
            let mut result = self.executor.execute_approved(ApprovedTool {
                context,
                call,
                cancellation,
            });
            result.call_id.clone_from(&call.id);
            Some(result)
        };
        self.receipts
            .finish(ticket, result.as_ref(), (self.now)())
            .map_err(|error| receipt_error(error, result.is_some()))?;
        Ok(result)
    }
}

fn receipt_error(error: anyhow::Error, tool_ran: bool) -> TurnError {
    TurnError::ReceiptFailed {
        reason: format!("{error:#}"),
        tool_ran,
    }
}
