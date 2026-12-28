use super::*;

#[test]
fn halt_check_errors_include_caller_diagnostics() {
    struct Broken;
    impl AuthorityEnvironment for Broken {
        fn halt_status(&self, _: &Path) -> Result<HaltStatus> {
            anyhow::bail!("test-only HALT detail")
        }
        fn capability(
            &self,
            _: &TurnContext,
            _: &ToolCall,
        ) -> Result<Option<RegisteredCapability>> {
            unreachable!("HALT is checked first")
        }
    }
    let root = tempfile::tempdir().unwrap();
    let denial = YanaAuthorityChain::new(Arc::new(Broken))
        .preflight_turn(&context(root.path()))
        .unwrap_err();
    assert!(!denial.reason.contains("test-only HALT detail"));
    assert!(denial.diagnostic.unwrap().contains("test-only HALT detail"));
}

#[test]
fn dangerous_commands_require_live_approval_and_the_guard_still_denies() {
    use crate::runtime::level::{verdict, LevelVerdict};

    let root = tempfile::tempdir().unwrap();
    let ctx = context(root.path());
    for command in ["git push", "mv a b", "gh pr view", "cargo add x"] {
        let facts = CallFacts {
            capability: GRANTABLE_CAPABILITY,
            command: Some(command),
            path: None,
            root: root.path(),
            sandboxed: true,
        };
        assert_eq!(verdict(ControlLevel::Sandboxed, &facts), LevelVerdict::Ask);
        assert!(!app_grant_may_cover(&facts));
        let proposed = call(serde_json::json!({"command": command}));
        let authority = YanaAuthorityChain::new(Arc::new(Environment {
            halt: HaltStatus::Clear,
            name: Some("command.execute"),
            require_human: true,
            expected_approval: Some(proposed.clone()),
        }));
        assert!(
            matches!(
                authority.authorize_tool(&ctx, &proposed),
                AuthorityDecision::HumanApprovalRequired { shadow: None, .. }
            ),
            "{command}"
        );
        assert!(matches!(
            authority.authorize_approved_tool(&ctx, &proposed),
            AuthorityDecision::Allow { lease_id: None, .. }
        ));
    }
    for args in [
        serde_json::json!({}),
        serde_json::json!({"command":"echo '"}),
        serde_json::json!({"command":"rm -rf /tmp/example"}),
    ] {
        let proposed = call(args);
        let authority = YanaAuthorityChain::new(Arc::new(Environment {
            halt: HaltStatus::Clear,
            name: Some("command.execute"),
            require_human: true,
            expected_approval: Some(proposed.clone()),
        }));
        assert!(matches!(
            authority.authorize_tool(&ctx, &proposed),
            AuthorityDecision::Deny(_)
        ));
        assert!(matches!(
            authority.authorize_approved_tool(&ctx, &proposed),
            AuthorityDecision::Deny(_)
        ));
    }
}

#[cfg(unix)]
#[test]
fn delegated_dangerous_command_needs_a_trusted_scoped_lease() {
    use crate::capability::lease::GrantRequest;

    struct Trusted;
    impl AuthorityEnvironment for Trusted {
        fn halt_status(&self, _: &Path) -> Result<HaltStatus> {
            Ok(HaltStatus::Clear)
        }
        fn capability(
            &self,
            _: &TurnContext,
            _: &ToolCall,
        ) -> Result<Option<RegisteredCapability>> {
            Ok(Some(RegisteredCapability {
                name: GRANTABLE_CAPABILITY.into(),
                requires_human_approval: true,
            }))
        }
        fn delegated_lease_store(&self, root: &Path) -> Result<Option<LeaseStore>> {
            Ok(Some(LeaseStore::for_root(root)))
        }
    }

    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let protocol = root.join(".claude/state");
    fs::create_dir_all(&protocol).unwrap();
    fs::write(protocol.join("locking-protocol-version"), "flock-v1\n").unwrap();
    let lease = LeaseStore::for_root(&root)
        .grant(GrantRequest {
            subject: "child".into(),
            capability: GRANTABLE_CAPABILITY.into(),
            allow: vec!["mv a b".into()],
            issued_by: "person".into(),
            expires_in_minutes: 10,
            invocation_budget: Some(1),
            ..GrantRequest::default()
        })
        .unwrap();
    let ctx = context(&root).for_subagent("child");
    let proposed = call(serde_json::json!({"command":"mv a b"}));
    let other = call(serde_json::json!({"command":"mv a c"}));
    let untrusted = super::authority(HaltStatus::Clear, Some(GRANTABLE_CAPABILITY));
    assert!(matches!(
        untrusted.authorize_tool(&ctx, &proposed),
        AuthorityDecision::Deny(_)
    ));
    let authority = YanaAuthorityChain::new(Arc::new(Trusted));
    assert!(matches!(
        authority.authorize_tool(&ctx, &other),
        AuthorityDecision::Deny(_)
    ));
    assert!(
        matches!(authority.authorize_tool(&ctx, &proposed), AuthorityDecision::Allow {lease_id: Some(id), ..} if id == lease.id)
    );
    assert!(matches!(
        authority.authorize_tool(&ctx, &proposed),
        AuthorityDecision::Deny(_)
    ));
}
