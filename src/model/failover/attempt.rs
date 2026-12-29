use crate::model::circuit_breaker::{Attempt, AttemptOutcome, CircuitBreaker};
use std::sync::Mutex;

/// Return a probe to the breaker even when the call exits without a health
/// signal, including if a provider or callback unwinds.
pub(super) struct RouteAttempt<'a> {
    breaker: &'a Mutex<CircuitBreaker>,
    attempt: Option<Attempt>,
}

impl<'a> RouteAttempt<'a> {
    pub(super) fn acquire(breaker: &'a Mutex<CircuitBreaker>) -> Option<Self> {
        let attempt = breaker.lock().ok()?.acquire_attempt()?;
        Some(Self {
            breaker,
            attempt: Some(attempt),
        })
    }

    pub(super) fn finish(mut self, outcome: AttemptOutcome) {
        self.complete(outcome);
    }

    fn complete(&mut self, outcome: AttemptOutcome) {
        if let (Some(attempt), Ok(mut breaker)) = (self.attempt.take(), self.breaker.lock()) {
            breaker.finish_attempt(attempt, outcome);
        }
    }
}

impl Drop for RouteAttempt<'_> {
    fn drop(&mut self) {
        if self.attempt.is_some() {
            self.complete(AttemptOutcome::NoHealthSignal);
        }
    }
}
