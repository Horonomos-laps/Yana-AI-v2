use super::*;

#[test]
fn closed_allows_attempts_until_max_failures() {
    let mut cb = CircuitBreaker::new();
    for _ in 0..MAX_FAILURES - 1 {
        assert!(cb.can_attempt());
        cb.record_failure();
    }
    assert!(cb.can_attempt());
    cb.record_failure();
    assert!(!cb.can_attempt());
}

#[test]
fn success_resets_to_closed() {
    let mut cb = CircuitBreaker::new();
    for _ in 0..MAX_FAILURES {
        cb.record_failure();
    }
    assert!(!cb.can_attempt());
    // Manually simulate cooldown elapsed by forcing HalfOpen + success.
    cb.state = State::HalfOpen;
    cb.record_success();
    assert_eq!(cb.state, State::Closed);
    assert!(cb.can_attempt());
}

#[test]
fn half_open_failure_escalates_backoff() {
    let mut cb = CircuitBreaker::new();
    for _ in 0..MAX_FAILURES {
        cb.record_failure();
    }
    assert_eq!(cb.backoff, COOLDOWN_INITIAL);
    cb.state = State::HalfOpen;
    cb.record_failure();
    assert_eq!(cb.backoff, COOLDOWN_INITIAL * COOLDOWN_MULTIPLIER);
}

#[test]
fn backoff_caps_at_max() {
    let mut cb = CircuitBreaker::new();
    // Reach Open the normal way first (resets backoff to
    // COOLDOWN_INITIAL, per Closed's failure-threshold arm — that
    // reset is intentional and tested separately below), then push
    // backoff right up to the cap and drive one more HalfOpen failure:
    // multiplying should saturate at COOLDOWN_MAX, not overflow past it.
    for _ in 0..MAX_FAILURES {
        cb.record_failure();
    }
    cb.backoff = COOLDOWN_MAX;
    cb.state = State::HalfOpen;
    cb.record_failure();
    assert_eq!(cb.backoff, COOLDOWN_MAX);
}

#[test]
fn failure_class_maps_status_codes_correctly() {
    assert_eq!(
        FailureClass::from_status(429),
        Some(FailureClass::RateLimited)
    );
    assert_eq!(
        FailureClass::from_status(500),
        Some(FailureClass::ServerError)
    );
    assert_eq!(
        FailureClass::from_status(503),
        Some(FailureClass::ServerError)
    );
    assert_eq!(
        FailureClass::from_status(401),
        Some(FailureClass::AuthInvalid)
    );
    assert_eq!(
        FailureClass::from_status(403),
        Some(FailureClass::AuthInvalid)
    );
    assert_eq!(
        FailureClass::from_status(404),
        Some(FailureClass::ClientError)
    );
    assert_eq!(FailureClass::from_status(200), None);
}

#[test]
fn new_breaker_is_open_health() {
    let cb = CircuitBreaker::new();
    assert_eq!(cb.health_state(), ProviderHealthState::Open);
}

#[test]
fn rate_limit_failures_produce_cooldown_not_disabled() {
    let mut cb = CircuitBreaker::new();
    for _ in 0..MAX_FAILURES {
        cb.record_failure_with_status(Some(429));
    }
    assert_eq!(cb.health_state(), ProviderHealthState::Cooldown);
    assert!(cb.credential_valid());
}

#[test]
fn auth_invalid_status_disables_immediately_regardless_of_failure_count() {
    let mut cb = CircuitBreaker::new();
    // A single 401 — not five failures — must disable the provider.
    cb.record_failure_with_status(Some(401));
    assert_eq!(cb.health_state(), ProviderHealthState::Disabled);
    assert!(!cb.credential_valid());
}

#[test]
fn client_error_status_does_not_trip_the_circuit() {
    let mut cb = CircuitBreaker::new();
    for _ in 0..(MAX_FAILURES * 3) {
        cb.record_failure_with_status(Some(404));
    }
    assert_eq!(cb.health_state(), ProviderHealthState::Open);
    assert!(cb.can_attempt());
}

#[test]
fn explicit_credential_invalid_forces_disabled_even_when_closed() {
    let mut cb = CircuitBreaker::new();
    assert_eq!(cb.health_state(), ProviderHealthState::Open);
    cb.set_credential_valid(false);
    assert_eq!(cb.health_state(), ProviderHealthState::Disabled);
}

#[test]
fn success_clears_disabled_back_to_open() {
    let mut cb = CircuitBreaker::new();
    cb.record_failure_with_status(Some(401));
    assert_eq!(cb.health_state(), ProviderHealthState::Disabled);
    cb.record_success();
    assert_eq!(cb.health_state(), ProviderHealthState::Open);
    assert!(cb.credential_valid());
}

#[test]
fn status_less_failure_path_matches_legacy_record_failure_exactly() {
    let mut a = CircuitBreaker::new();
    let mut b = CircuitBreaker::new();
    for _ in 0..MAX_FAILURES {
        a.record_failure();
        b.record_failure_with_status(None);
    }
    assert_eq!(a.state, b.state);
    assert_eq!(a.failure_count, b.failure_count);
    assert_eq!(a.backoff, b.backoff);
    assert_eq!(a.health_state(), b.health_state());
}

struct ManualClock(std::sync::Mutex<Instant>);

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
}

impl ManualClock {
    fn advance(&self, duration: Duration) {
        *self.0.lock().unwrap() += duration;
    }
}

#[test]
fn invalid_credentials_cannot_probe_after_the_old_max_cooldown() {
    let clock = Arc::new(ManualClock(std::sync::Mutex::new(Instant::now())));
    let mut breaker = CircuitBreaker::with_clock(clock.clone());
    breaker.record_failure_with_status(Some(401));
    clock.advance(COOLDOWN_MAX * 2);
    assert!(!breaker.can_attempt());
    assert_eq!(breaker.health_state(), ProviderHealthState::Disabled);
    breaker.set_credential_valid(true);
    assert!(breaker.can_attempt());
}

#[test]
fn only_one_recovery_probe_is_admitted_and_a_client_error_releases_it() {
    let clock = Arc::new(ManualClock(std::sync::Mutex::new(Instant::now())));
    let mut breaker = CircuitBreaker::with_clock(clock.clone());
    let stale = breaker.acquire_attempt().unwrap();
    for _ in 0..MAX_FAILURES {
        breaker.record_failure();
    }
    assert_eq!(breaker.cooldown_remaining_secs(), Some(60));
    clock.advance(COOLDOWN_INITIAL);
    assert!(breaker.can_attempt());
    breaker.finish_attempt(stale, AttemptOutcome::Success);
    assert!(!breaker.can_attempt());
    breaker.record_failure_with_status(Some(400));
    assert!(breaker.can_attempt());
    assert!(!breaker.can_attempt());
    breaker.record_success();
    assert!(breaker.can_attempt());
}
