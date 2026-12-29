//! Failover tests for credential-pool rotation inside a route.

use super::test_support::*;
use super::{CredentialPool, FailoverProvider, ProviderError, Secret};
use crate::model::provider_error::ProviderErrorKind;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn zero_retry_after_cannot_spin_the_rotation_loop() {
    // 20 scripted 429s with Retry-After: 0, then an untyped error. If the
    // router spins, it consumes the script and ends on the untyped error, so
    // the call count is far above the two keys in the pool.
    let script = vec![Step::HttpRetryAfter(429, 0); 20];
    let primary = Fake::new("primary", script, Step::Untyped);
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(1),
    )
    .with_primary_pool(key_pool(&["k1", "k2"]));
    let (result, _) = run(&router);
    assert!(
        result.is_ok(),
        "the fallback provider should answer once both keys are parked"
    );
    assert_eq!(primary.calls(), 2, "one attempt per key, never more");
}

#[test]
fn rate_limited_key_rotates_to_the_next_key_without_leaving_the_provider() {
    let primary = Fake::new("primary", vec![Step::Http(429, "slow")], Step::Ok("ok"));
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(1),
    )
    .with_primary_pool(key_pool(&["k1", "k2"]));
    let (result, chunks) = run(&router);
    assert!(result.is_ok());
    assert_eq!(keys_seen(&primary), vec!["k1", "k2"]);
    assert_eq!(chunks, vec!["ok:caller-model"]);
    assert_eq!(backup.calls(), 0);
}

#[test]
fn rotation_does_not_trip_the_breaker_while_a_good_key_remains() {
    // A 401 on one key would normally park the whole route for a long time.
    let primary = Fake::new("primary", vec![Step::Http(401, "bad key")], Step::Ok("ok"));
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(1),
    )
    .with_primary_pool(key_pool(&["bad", "good"]));
    assert!(run(&router).0.is_ok());
    assert!(
        run(&router).0.is_ok(),
        "route must still be usable on the next turn"
    );
    assert_eq!(backup.calls(), 0);
    assert_eq!(keys_seen(&primary), vec!["bad", "good", "good"]);
}

#[test]
fn every_key_rate_limited_then_the_fallback_provider_is_used() {
    let primary = Fake::new("primary", vec![], Step::Http(429, "slow"));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(1),
    )
    .with_primary_pool(key_pool(&["k1", "k2"]));
    let (result, _) = run(&router);
    assert!(result.is_ok());
    assert_eq!(primary.calls(), 2, "one attempt per key, no more");
    assert_eq!(backup.calls(), 1);
}

#[test]
fn a_route_with_no_usable_key_is_skipped_without_calling_the_provider() {
    let primary = Fake::new("primary", vec![], Step::Ok("nope"));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(1),
    )
    .with_primary_pool(key_pool(&[]));
    assert!(run(&router).0.is_ok());
    assert_eq!(primary.calls(), 0);
}

#[test]
fn a_fallback_route_can_have_its_own_pool() {
    let primary = Fake::new("primary", vec![], Step::Http(503, "down"));
    let backup = Fake::new("backup", vec![Step::Http(429, "slow")], Step::Ok("ok"));
    let mut fallback = route(&backup, "b", Some("unused-single-key"));
    fallback.pool = Some(key_pool(&["b1", "b2"]));
    let router = router(primary, vec![fallback], fast_policy(1));
    assert!(run(&router).0.is_ok());
    assert_eq!(keys_seen(&backup), vec!["b1", "b2"]);
}

#[test]
fn no_key_appears_in_the_final_error_text() {
    let secret = "sk-FAKEKEYFAKEKEY1234567890";
    let leaky: &'static str = Box::leak(format!("invalid key {secret}").into_boxed_str());
    let primary = Fake::new("primary", vec![], Step::Http(401, leaky));
    let router = router(primary, vec![], fast_policy(1)).with_primary_pool(key_pool(&[secret]));
    let error = run(&router).0.unwrap_err();
    assert!(
        !format!("{error:#} {error:?}").contains("FAKEKEYFAKEKEY"),
        "{error:#}"
    );
}

#[test]
fn a_pooled_forbidden_key_can_recover_without_reenabling_the_route() {
    let clock = ManualClock::new();
    let primary = Fake::new(
        "primary",
        vec![Step::Http(403, "region blocked")],
        Step::Ok("ok"),
    );
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let pool = CredentialPool::new("TEST_KEY", vec![Secret::new("key")], clock.clone());
    let router = FailoverProvider::new(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(1),
        clock.clone(),
        |_| panic!("auth failure must not wait inline"),
    )
    .with_primary_pool(Arc::new(pool));
    assert!(run(&router).0.is_ok());
    assert!(run(&router).0.is_ok());
    assert_eq!(primary.calls(), 1);
    assert_eq!(backup.calls(), 2);
    clock.advance(Duration::from_secs(3600));
    assert!(run(&router).0.is_ok());
    assert_eq!(primary.calls(), 2);
    assert_eq!(backup.calls(), 2);
}

#[test]
fn losing_a_lease_during_wait_does_not_allow_fallback_for_an_unknown_error() {
    let clock = ManualClock::new();
    let primary = Fake::new("primary", vec![], Step::Http(302, "redirect"));
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let pool = Arc::new(CredentialPool::new(
        "TEST_KEY",
        vec![Secret::new("key")],
        clock.clone(),
    ));
    let concurrent_pool = pool.clone();
    let router = FailoverProvider::new(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(2),
        clock,
        move |_| {
            let lease = concurrent_pool.acquire().unwrap();
            concurrent_pool.report(&lease, &ProviderError::from_http("p", 401, "", None));
        },
    )
    .with_primary_pool(pool);

    let error = run(&router).0.unwrap_err();
    assert_eq!(kind_of(&error), Some(ProviderErrorKind::Unknown));
    assert_eq!(primary.calls(), 1);
    assert_eq!(backup.calls(), 0);
}
