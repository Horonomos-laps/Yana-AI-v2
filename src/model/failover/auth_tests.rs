use super::test_support::*;
use super::*;
use std::sync::Barrier;

fn call(router: &FailoverProvider, key: &str) -> Result<(ChatUsage, StreamOutcome)> {
    router.stream_chat(Some(key), "model", None, &[], &[], &mut |_| Ok(()))
}

#[test]
fn changing_primary_keys_never_readmits_a_rejected_key() {
    let primary = Fake::new(
        "anthropic",
        vec![Step::Http(401, ""), Step::Http(400, "API_KEY_INVALID")],
        Step::Ok("ok"),
    );
    let router = router(primary.clone(), vec![], fast_policy(1));

    for key in ["first-rejected", "second-rejected"] {
        let error = call(&router, key).unwrap_err();
        assert_eq!(kind_of(&error), Some(ProviderErrorKind::Auth));
        assert!(call(&router, key)
            .unwrap_err()
            .to_string()
            .contains("credential disabled"));
    }
    assert!(call(&router, "replacement").is_ok());
    assert!(call(&router, "first-rejected").is_err());
    assert!(call(&router, "second-rejected").is_err());
    assert!(router
        .list_models(Some("first-rejected"))
        .unwrap_err()
        .to_string()
        .contains("credential disabled"));
    assert!(
        matches!(router.health(Some("second-rejected")), ProviderHealth::Unavailable(detail) if detail.contains("credential disabled"))
    );
    assert_eq!(
        keys_seen(&primary),
        ["first-rejected", "second-rejected", "replacement"]
    );
}

#[test]
fn in_flight_old_key_rejection_cannot_disable_the_new_key() {
    struct ConcurrentProvider {
        started: Barrier,
        finish: Barrier,
    }

    impl ChatProvider for ConcurrentProvider {
        fn name(&self) -> &str {
            "anthropic"
        }
        fn default_model(&self) -> &str {
            "model"
        }
        fn requires_key(&self) -> bool {
            true
        }
        fn env_var(&self) -> &str {
            "ANTHROPIC_API_KEY"
        }
        fn stream_chat(
            &self,
            key: Option<&str>,
            _: &str,
            _: Option<&str>,
            _: &[ChatMessage],
            _: &[ToolSpec],
            _: &mut dyn FnMut(&str) -> Result<()>,
        ) -> Result<(ChatUsage, StreamOutcome)> {
            if key == Some("old") {
                self.started.wait();
                self.finish.wait();
                return Err(ProviderError::from_http(self.name(), 401, "", None).into());
            }
            Ok((ChatUsage::default(), StreamOutcome::Text))
        }
    }

    let primary = Arc::new(ConcurrentProvider {
        started: Barrier::new(2),
        finish: Barrier::new(2),
    });
    let router = router(primary.clone(), vec![], fast_policy(1));
    std::thread::scope(|scope| {
        let old = scope.spawn(|| call(&router, "old").unwrap_err());
        primary.started.wait();
        let new = call(&router, "new");
        primary.finish.wait();
        assert!(new.is_ok());
        assert_eq!(kind_of(&old.join().unwrap()), Some(ProviderErrorKind::Auth));
    });
    assert!(call(&router, "new").is_ok());
    assert!(router.check_primary_key(Some("old")).is_err());
}

#[test]
fn an_owner_can_revalidate_an_auth_disabled_fallback() {
    let primary = Fake::new("anthropic", vec![], Step::Http(503, ""));
    let backup = Fake::new("openai", vec![Step::Http(403, "")], Step::Ok("ok"));
    let router = router(
        primary,
        vec![route(&backup, "b", Some("backup-key"))],
        fast_policy(1),
    );
    assert!(!router.revalidate_fallback(0).unwrap());
    assert!(run(&router).0.is_err());
    assert!(run(&router).0.is_err());
    assert_eq!(backup.calls(), 1);
    assert!(!router.revalidate_fallback(1).unwrap());
    assert!(router.revalidate_fallback(0).unwrap());
    assert!(run(&router).0.is_ok());
    assert_eq!(keys_seen(&backup), ["backup-key", "backup-key"]);
}

#[test]
fn a_model_list_key_rejection_also_rejects_the_primary_key() {
    let primary = Fake::new("anthropic", vec![], Step::Ok("ok"));
    let router = router(primary.clone(), vec![], fast_policy(1));
    let key = "invalid-on-list";
    let error = router.list_models(Some(key)).unwrap_err();
    assert_eq!(kind_of(&error), Some(ProviderErrorKind::Auth));
    assert!(!format!("{error:#} {error:?}").contains(key));
    assert!(call(&router, key).is_err());
    assert!(primary.keys_seen.lock().unwrap().is_empty());
    assert!(call(&router, "new").is_ok());
}

#[test]
fn model_list_and_health_forbidden_leave_chat_available() {
    let primary = Fake::new("anthropic", vec![], Step::Ok("ok"));
    let router = router(primary.clone(), vec![], fast_policy(1));
    let key = "rejected-on-list";
    let error = router.list_models(Some(key)).unwrap_err();
    assert_eq!(kind_of(&error), Some(ProviderErrorKind::Auth));
    assert!(error.to_string().contains("permissions"));
    assert!(!format!("{error:#} {error:?}").contains(key));
    assert!(call(&router, key).is_ok());
    assert!(matches!(
        router.health(Some(key)),
        ProviderHealth::Unavailable(_)
    ));
    assert!(call(&router, key).is_ok());
    assert_eq!(keys_seen(&primary), [key, key]);
}

#[test]
fn chat_forbidden_cools_only_that_key_and_model() {
    use crate::model::credential_pool::FORBIDDEN_COOLDOWN;

    let primary = Fake::new("anthropic", vec![Step::Http(403, "")], Step::Ok("ok"));
    let clock = ManualClock::new();
    let router = FailoverProvider::new(
        primary.clone(),
        vec![],
        fast_policy(1),
        clock.clone(),
        |_| panic!("a forbidden response must not wait inline"),
    );
    let error = call(&router, "restricted").unwrap_err();
    assert!(error.to_string().contains("permissions"));
    let error = call(&router, "restricted").unwrap_err();
    assert!(error.to_string().contains("cooling down for this model"));
    assert_eq!(primary.calls(), 1);
    assert!(router
        .stream_chat(Some("restricted"), "other", None, &[], &[], &mut |_| Ok(()))
        .is_ok());
    assert!(call(&router, "other-key").is_ok());
    assert!(router.check_primary_key(Some("restricted")).is_ok());
    clock.advance(FORBIDDEN_COOLDOWN - Duration::from_secs(1));
    assert!(call(&router, "restricted").is_err());
    clock.advance(Duration::from_secs(1));
    assert!(call(&router, "restricted").is_ok());
    assert_eq!(
        keys_seen(&primary),
        ["restricted", "restricted", "other-key", "restricted"]
    );
}

#[test]
fn a_callback_error_does_not_hide_a_fallback_auth_rejection() {
    let primary = Fake::new("anthropic", vec![], Step::Http(503, ""));
    let backup = Fake::new("openai", vec![Step::AuthAfterCallbackError], Step::Ok("ok"));
    let router = router(
        primary,
        vec![route(&backup, "b", Some("backup-key"))],
        fast_policy(1),
    );
    let error = router
        .stream_chat(Some("key"), "m", None, &[], &[], &mut |_| {
            Err(anyhow!("stopped"))
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "stream output callback failed");
    assert!(run(&router).0.is_err());
    assert_eq!(backup.calls(), 1);
    assert!(router.revalidate_fallback(0).unwrap());
    assert!(run(&router).0.is_ok());
}
