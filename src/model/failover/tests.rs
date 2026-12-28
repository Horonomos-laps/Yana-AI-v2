//! Failover tests for routing, retry, breaker and output rules.

use super::test_support::*;
use super::*;
use crate::model::provider_error::ProviderErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[test]
fn healthy_primary_is_used_with_the_callers_model_and_key() {
    let primary = Fake::new("primary", vec![], Step::Ok("hi"));
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b-model", Some("b-key"))],
        fast_policy(2),
    );
    let (result, chunks) = run(&router);
    assert!(result.is_ok());
    assert_eq!(chunks, vec!["hi:caller-model"]);
    assert_eq!(backup.calls(), 0);
    assert_eq!(
        primary.keys_seen.lock().unwrap()[0].as_deref(),
        Some("caller-key")
    );
}

#[test]
fn rate_limited_primary_falls_back_with_the_fallbacks_own_model_and_key() {
    let primary = Fake::new("primary", vec![], Step::Http(429, "slow down"));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b-model", Some("b-key"))],
        fast_policy(1),
    );
    let (result, chunks) = run(&router);
    assert!(result.is_ok());
    assert_eq!(chunks, vec!["ok:b-model"]);
    assert_eq!(
        backup.keys_seen.lock().unwrap()[0].as_deref(),
        Some("b-key")
    );
    assert_eq!(primary.calls(), 1);
}

#[test]
fn transient_error_is_retried_on_the_same_route_before_failover() {
    let primary = Fake::new(
        "primary",
        vec![Step::Http(503, "busy")],
        Step::Ok("second try"),
    );
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(2),
    );
    let (result, _) = run(&router);
    assert!(result.is_ok());
    assert_eq!(primary.calls(), 2);
    assert_eq!(backup.calls(), 0);
}

#[test]
fn context_overflow_and_bad_request_never_fail_over() {
    for (status, body, kind) in [
        (
            400,
            "prompt is too long",
            ProviderErrorKind::ContextOverflow,
        ),
        (400, "malformed", ProviderErrorKind::BadRequest),
    ] {
        let primary = Fake::new("primary", vec![], Step::Http(status, body));
        let backup = Fake::new("backup", vec![], Step::Ok("nope"));
        let router = router(
            primary.clone(),
            vec![route(&backup, "b", None)],
            fast_policy(2),
        );
        let (result, _) = run(&router);
        assert_eq!(kind_of(&result.unwrap_err()), Some(kind));
        assert_eq!(primary.calls(), 1, "{body}: not retried");
        assert_eq!(backup.calls(), 0, "{body}: not failed over");
    }
}

#[test]
fn auth_error_fails_over_without_retrying_the_same_key() {
    let primary = Fake::new("primary", vec![], Step::Http(401, "bad key"));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(3),
    );
    let (result, _) = run(&router);
    assert!(result.is_ok());
    assert_eq!(primary.calls(), 1);
}

#[test]
fn no_failover_once_output_was_streamed() {
    let primary = Fake::new("primary", vec![], Step::HttpAfterOutput(503));
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(3),
    );
    let (result, chunks) = run(&router);
    assert_eq!(
        kind_of(&result.unwrap_err()),
        Some(ProviderErrorKind::Overloaded)
    );
    assert_eq!(chunks, vec!["partial"], "user must not see a second answer");
    assert_eq!(primary.calls(), 1);
    assert_eq!(backup.calls(), 0);
}

#[test]
fn failover_after_output_is_allowed_only_when_the_policy_says_so() {
    let primary = Fake::new("primary", vec![], Step::HttpAfterOutput(503));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let policy = FailoverPolicy {
        allow_failover_after_output: true,
        ..fast_policy(1)
    };
    let router = router(primary, vec![route(&backup, "b", None)], policy);
    let (result, _) = run(&router);
    assert!(result.is_ok());
    assert_eq!(backup.calls(), 1);
}

#[test]
fn untyped_error_stops_immediately_with_a_safe_message() {
    let primary = Fake::new("primary", vec![], Step::Untyped);
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(3),
    );
    let (result, _) = run(&router);
    assert_eq!(
        result.unwrap_err().to_string(),
        "provider call failed without a classified error"
    );
    assert_eq!(primary.calls(), 1);
    assert_eq!(backup.calls(), 0);
}

#[test]
fn the_final_error_keeps_why_each_route_failed() {
    let primary = Fake::new("primary", vec![], Step::Http(401, "bad key"));
    let backup = Fake::new("backup", vec![], Step::Http(503, "busy"));
    let router = router(primary, vec![route(&backup, "b", None)], fast_policy(1));
    let text = format!("{:#}", run(&router).0.unwrap_err());
    assert!(
        text.contains("primary (Auth)"),
        "the first route's cause must survive: {text}"
    );
    assert!(text.contains("backup (Overloaded)"), "{text}");
}

#[test]
fn retry_wait_honors_retry_after_but_never_goes_below_the_backoff() {
    let policy = FailoverPolicy::default();
    let error = |retry_after: Option<Duration>| ProviderError::from_http("p", 429, "", retry_after);
    assert_eq!(policy.retry_wait(&error(None)), policy.retry_backoff);
    assert_eq!(
        policy.retry_wait(&error(Some(Duration::from_secs(4)))),
        Duration::from_secs(4)
    );
    assert_eq!(
        policy.retry_wait(&error(Some(Duration::from_millis(1)))),
        policy.retry_backoff
    );
}

#[test]
fn all_routes_failing_reports_every_route_and_keeps_the_last_kind() {
    let primary = Fake::new("primary", vec![], Step::Http(503, "busy"));
    let backup = Fake::new("backup", vec![], Step::Http(529, "overloaded"));
    let router = router(primary, vec![route(&backup, "b", None)], fast_policy(1));
    let (result, _) = run(&router);
    let error = result.unwrap_err();
    let text = format!("{error:#}");
    assert!(
        text.contains("primary") && text.contains("backup"),
        "{text}"
    );
    assert_eq!(kind_of(&error), Some(ProviderErrorKind::Overloaded));
}

#[test]
fn a_route_that_keeps_failing_is_skipped_once_its_breaker_opens() {
    // The breaker opens after 5 consecutive failures (MAX_FAILURES in
    // circuit_breaker.rs). Six turns: the primary is tried 5 times, then skipped.
    let primary = Fake::new("primary", vec![], Step::Http(500, "boom"));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(1),
    );
    for _ in 0..6 {
        assert!(run(&router).0.is_ok());
    }
    assert_eq!(primary.calls(), 5);
    assert_eq!(backup.calls(), 6);
}

#[test]
fn disabled_route_gives_a_clear_error() {
    let primary = Fake::new("primary", vec![], Step::Http(401, "bad key"));
    let router = router(primary.clone(), vec![], fast_policy(1));
    assert!(run(&router).0.is_err());
    // An auth failure rejects this caller credential immediately.
    let error = run(&router).0.unwrap_err();
    assert!(error.to_string().contains("credential disabled"), "{error}");
    assert_eq!(primary.calls(), 1);
}

#[test]
fn long_retry_after_skips_inline_waiting_and_uses_the_next_provider() {
    struct Slow(AtomicUsize);
    impl ChatProvider for Slow {
        fn name(&self) -> &str {
            "slow"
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
            _: &[ChatMessage],
            _: &[ToolSpec],
            _: &mut dyn FnMut(&str) -> Result<()>,
        ) -> Result<(ChatUsage, StreamOutcome)> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(anyhow::Error::new(ProviderError::from_http(
                "slow",
                429,
                "",
                Some(Duration::from_secs(600)),
            )))
        }
    }
    let primary = Arc::new(Slow(AtomicUsize::new(0)));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(3),
    );
    assert!(run(&router).0.is_ok());
    assert_eq!(
        primary.0.load(Ordering::SeqCst),
        1,
        "must not retry a 10 minute wait inline"
    );
}

#[test]
fn identity_and_supported_features_come_from_the_primary() {
    let primary = Fake::new("primary", vec![], Step::Ok("x"));
    let backup = Fake::new("backup", vec![], Step::Ok("x"));
    let router = router(primary, vec![route(&backup, "b", None)], fast_policy(1));
    assert_eq!(router.name(), "primary");
    assert_eq!(router.default_model(), "fake-default");
    assert!(!router.requires_key());
}

#[test]
fn provider_and_callback_errors_cannot_expose_the_callers_key() {
    let key = "distinct_opaque-caller-key";
    for classified in [false, true] {
        let primary = Fake::new(key, vec![], Step::ReflectKey(classified));
        let router = router(primary, vec![], fast_policy(1));
        let error = router
            .stream_chat(Some(key), "m", None, &[], &[], &mut |_| Ok(()))
            .unwrap_err();
        assert_eq!(
            kind_of(&error),
            classified.then_some(ProviderErrorKind::Auth)
        );
        assert!(!format!("{error} {error:#} {error:?}").contains(key));
        let error = router.list_models(Some(key)).unwrap_err();
        assert!(!format!("{error} {error:#} {error:?}").contains(key));
        assert!(!format!("{:?}", router.health(Some(key))).contains(key));
    }

    let primary = Fake::new("primary", vec![], Step::Ok("first"));
    let backup = Fake::new("backup", vec![], Step::Ok("second"));
    let policy = FailoverPolicy {
        allow_failover_after_output: true,
        ..fast_policy(3)
    };
    let router = router(primary.clone(), vec![route(&backup, "b", None)], policy);
    let error = router
        .stream_chat(Some(key), "m", None, &[], &[], &mut |_| {
            Err(anyhow!("{key}"))
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "stream output callback failed");
    assert!(!format!("{error:?}").contains(key));
    assert_eq!(primary.calls(), 1);
    assert_eq!(backup.calls(), 0);
}

#[test]
fn an_open_breaker_stops_retries_in_the_current_turn() {
    let primary = Fake::new("primary", vec![], Step::Http(503, "busy"));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let router = router(
        primary.clone(),
        vec![route(&backup, "b", None)],
        fast_policy(20),
    );
    assert!(run(&router).0.is_ok());
    assert_eq!(primary.calls(), 5);
    assert_eq!(backup.calls(), 1);
}

#[test]
fn inline_retry_uses_injected_wait_and_respects_the_full_delay_limit() {
    let primary = Fake::new(
        "primary",
        vec![Step::HttpRetryAfter(503, 2)],
        Step::Ok("ok"),
    );
    let waits = Arc::new(Mutex::new(Vec::new()));
    let observed = waits.clone();
    let router = FailoverProvider::new(
        primary.clone(),
        vec![],
        FailoverPolicy::default(),
        ManualClock::new(),
        move |pause| observed.lock().unwrap().push(pause),
    );
    assert!(run(&router).0.is_ok());
    assert_eq!(primary.calls(), 2);
    assert_eq!(*waits.lock().unwrap(), vec![Duration::from_secs(2)]);

    let primary = Fake::new("primary", vec![], Step::Http(503, "busy"));
    let backup = Fake::new("backup", vec![], Step::Ok("ok"));
    let policy = FailoverPolicy {
        retry_backoff: Duration::from_secs(6),
        ..FailoverPolicy::default()
    };
    let router = FailoverProvider::new(
        primary.clone(),
        vec![route(&backup, "b", None)],
        policy,
        ManualClock::new(),
        |_| panic!("wait exceeds the inline limit"),
    );
    assert!(run(&router).0.is_ok());
    assert_eq!(primary.calls(), 1);
    assert_eq!(backup.calls(), 1);
}

#[test]
fn tool_calls_without_offered_tools_are_rejected() {
    let primary = Fake::new("primary", vec![], Step::ToolCalls);
    let backup = Fake::new("backup", vec![], Step::Ok("nope"));
    let router = router(primary, vec![route(&backup, "b", None)], fast_policy(1));
    assert_eq!(
        run(&router).0.unwrap_err().to_string(),
        "provider returned tool calls without tools"
    );
    assert_eq!(backup.calls(), 0);
}

#[test]
fn fallback_summary_keeps_model_not_found_guidance_in_plain_display() {
    let primary = Fake::new("openai", vec![], Step::Http(404, "model and opaque key"));
    let backup = Fake::new("anthropic", vec![], Step::Http(503, "busy"));
    let router = router(primary, vec![route(&backup, "b", None)], fast_policy(1));
    let error = run(&router).0.unwrap_err().to_string();
    assert!(error.contains("check its ID and your account's access"));
    assert!(error.contains("retry later or try another provider"));
    assert!(!error.contains("opaque key"));
}
