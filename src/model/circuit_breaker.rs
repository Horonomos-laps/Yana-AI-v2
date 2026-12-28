//! Per-route circuit breaker with a single recovery probe after cooldown.

use super::credential_pool::{Clock, SystemClock};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_FAILURES: u32 = 5;
const COOLDOWN_INITIAL: Duration = Duration::from_secs(60);
const COOLDOWN_MAX: Duration = Duration::from_secs(1_800);
const COOLDOWN_MULTIPLIER: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    RateLimited,
    ServerError,
    AuthInvalid,
    ClientError,
}

impl FailureClass {
    pub fn from_status(status: u16) -> Option<Self> {
        match status {
            429 => Some(Self::RateLimited),
            500..=599 => Some(Self::ServerError),
            401 | 403 => Some(Self::AuthInvalid),
            400..=499 => Some(Self::ClientError),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderHealthState {
    Open,
    Cooldown,
    Disabled,
}

/// Ties an in-flight result to the circuit state that admitted it.
pub(super) struct Attempt(u64);

pub(super) enum AttemptOutcome {
    Success,
    Failure(Option<u16>),
    NoHealthSignal,
}

pub struct CircuitBreaker {
    state: State,
    failure_count: u32,
    cooldown_until: Option<Instant>,
    backoff: Duration,
    credential_valid: bool,
    generation: u64,
    clock: Arc<dyn Clock>,
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::with_clock(Arc::new(SystemClock))
    }
}

impl CircuitBreaker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self {
            state: State::Closed,
            failure_count: 0,
            cooldown_until: None,
            backoff: COOLDOWN_INITIAL,
            credential_valid: true,
            generation: 0,
            clock,
        }
    }

    /// Admits a call, reserving the sole probe after cooldown if needed.
    /// After admission, record a result or abandon the attempt.
    pub fn can_attempt(&mut self) -> bool {
        self.acquire_attempt().is_some()
    }

    pub(super) fn acquire_attempt(&mut self) -> Option<Attempt> {
        if self.health_state() != ProviderHealthState::Open {
            return None;
        }
        if self.state == State::Open {
            self.state = State::HalfOpen;
        }
        Some(Attempt(self.generation))
    }

    /// Seconds left on a timed cooldown.
    pub fn cooldown_remaining_secs(&self) -> Option<u64> {
        if !self.credential_valid || self.state != State::Open {
            return None;
        }
        let remaining = self
            .cooldown_until?
            .checked_duration_since(self.clock.now())?;
        (!remaining.is_zero()).then_some(remaining.as_secs())
    }

    pub fn record_success(&mut self) {
        if self.state != State::Closed {
            self.generation += 1;
        }
        self.state = State::Closed;
        self.failure_count = 0;
        self.cooldown_until = None;
        self.backoff = COOLDOWN_INITIAL;
        self.credential_valid = true;
    }

    pub fn record_failure(&mut self) {
        self.failure_count = self.failure_count.saturating_add(1);
        match self.state {
            State::HalfOpen => {
                self.backoff = (self.backoff * COOLDOWN_MULTIPLIER).min(COOLDOWN_MAX);
                self.open();
            }
            State::Closed if self.failure_count >= MAX_FAILURES => {
                self.backoff = COOLDOWN_INITIAL;
                self.open();
            }
            _ => {}
        }
    }

    pub fn record_failure_with_status(&mut self, status: Option<u16>) {
        match status.and_then(FailureClass::from_status) {
            Some(FailureClass::AuthInvalid) => self.set_credential_valid(false),
            Some(FailureClass::ClientError) => self.abandon_attempt(),
            _ => self.record_failure(),
        }
    }

    /// Release a probe when no provider-health signal was obtained.
    pub fn abandon_attempt(&mut self) {
        if self.state == State::HalfOpen {
            self.state = State::Open;
            self.generation += 1;
        }
    }

    pub(super) fn finish_attempt(&mut self, attempt: Attempt, outcome: AttemptOutcome) {
        if attempt.0 != self.generation {
            return;
        }
        match outcome {
            AttemptOutcome::Success => self.record_success(),
            AttemptOutcome::Failure(status) => self.record_failure_with_status(status),
            AttemptOutcome::NoHealthSignal => self.abandon_attempt(),
        }
    }

    /// An invalid credential stays disabled until explicitly revalidated.
    pub fn set_credential_valid(&mut self, valid: bool) {
        match (self.credential_valid, valid) {
            (true, false) => {
                self.credential_valid = false;
                self.state = State::Open;
                self.cooldown_until = None;
                self.generation += 1;
            }
            (false, true) => self.record_success(),
            _ => {}
        }
    }

    pub fn credential_valid(&self) -> bool {
        self.credential_valid
    }

    pub fn health_state(&self) -> ProviderHealthState {
        if !self.credential_valid {
            return ProviderHealthState::Disabled;
        }
        match self.state {
            State::Closed => ProviderHealthState::Open,
            State::Open
                if self
                    .cooldown_until
                    .is_some_and(|until| self.clock.now() >= until) =>
            {
                ProviderHealthState::Open
            }
            _ => ProviderHealthState::Cooldown,
        }
    }

    fn open(&mut self) {
        self.state = State::Open;
        // If the clock cannot represent the deadline, keep the circuit open.
        self.cooldown_until = self.clock.now().checked_add(self.backoff);
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests;
