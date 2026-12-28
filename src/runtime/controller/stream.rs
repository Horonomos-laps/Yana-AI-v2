use super::{CancellationToken, TurnEngine, TurnError};
use crate::model::provider::ChatUsage;
use crate::model::provider_error::ProviderError;
use crate::model::tool::StreamOutcome;
use crate::runtime::{RuntimeEvent, TurnRequest};

pub(super) enum ProviderRound {
    Complete(String, ChatUsage, StreamOutcome),
    Cancelled(String),
}

impl TurnEngine {
    pub(super) fn provider_round(
        &self,
        request: &TurnRequest,
        cancellation: &CancellationToken,
        emit: &mut dyn FnMut(RuntimeEvent),
    ) -> Result<ProviderRound, TurnError> {
        if cancellation.is_cancelled() {
            return Ok(ProviderRound::Cancelled(String::new()));
        }
        emit(RuntimeEvent::MessageStarted);
        if cancellation.is_cancelled() {
            return Ok(ProviderRound::Cancelled(String::new()));
        }
        let mut reply = String::new();
        let result = self.provider.stream_chat(
            request.api_key(),
            &request.model,
            request.system.as_deref(),
            &request.messages,
            &request.tools,
            &mut |chunk| {
                anyhow::ensure!(!cancellation.is_cancelled(), "generation cancelled by user");
                reply.push_str(chunk);
                emit(RuntimeEvent::TextDelta(chunk.into()));
                anyhow::ensure!(!cancellation.is_cancelled(), "generation cancelled by user");
                Ok(())
            },
        );
        // A provider (including FailoverProvider) may wrap or replace the callback error.
        if cancellation.is_cancelled() {
            return Ok(ProviderRound::Cancelled(reply));
        }
        match result {
            Ok((usage, outcome)) => {
                emit(RuntimeEvent::Metrics(usage));
                if !cancellation.is_cancelled() {
                    emit(RuntimeEvent::MessageCompleted(reply.clone()));
                }
                if cancellation.is_cancelled() {
                    Ok(ProviderRound::Cancelled(reply))
                } else {
                    Ok(ProviderRound::Complete(reply, usage, outcome))
                }
            }
            Err(error) => {
                let message = error
                    .downcast_ref::<ProviderError>()
                    .map_or_else(|| "provider call failed".into(), ToString::to_string);
                let error = TurnError::Provider(message);
                emit(RuntimeEvent::Error {
                    message: error.to_string(),
                });
                Err(error)
            }
        }
    }
}
