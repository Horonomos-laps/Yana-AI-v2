use super::*;
use crate::runtime::{IntentDeclaration, SessionContext, TurnOrigin};
use std::fs;

mod corrections;

struct Environment {
    halt: HaltStatus,
    name: Option<&'static str>,
    require_human: bool,
    expected_approval: Option<ToolCall>,
}

impl AuthorityEnvironment for Environment {
    fn halt_status(&self, _: &Path) -> Result<HaltStatus> {
        Ok(self.halt)
    }

    fn capability(&self, _: &TurnContext, _: &ToolCall) -> Result<Option<RegisteredCapability>> {
        Ok(self.name.map(|name| RegisteredCapability {
            name: name.into(),
            requires_human_approval: self.require_human,
        }))
    }

    fn confirmed_approval(&self, _: &TurnContext, call: &ToolCall) -> Result<bool> {
        Ok(self.expected_approval.as_ref() == Some(call))
    }
}

fn call(arguments: serde_json::Value) -> ToolCall {
    ToolCall {
        id: "call".into(),
        name: "tool".into(),
        arguments_json: arguments.to_string(),
    }
}

fn context(root: &Path) -> TurnContext {
    TurnContext::new(
        SessionContext::new("session", root.into()),
        TurnOrigin::Terminal,
        true,
    )
}

fn authority(halt: HaltStatus, name: Option<&'static str>) -> YanaAuthorityChain {
    YanaAuthorityChain::new(Arc::new(Environment {
        halt,
        name,
        require_human: false,
        expected_approval: None,
    }))
}

#[test]
fn missing_halt_registry_and_external_disclosure_deny() {
    let root = tempfile::tempdir().unwrap();
    let ctx = context(root.path());
    let proposed = call(serde_json::json!({}));
    for halt in [HaltStatus::Active, HaltStatus::Unknown] {
        assert!(matches!(
            authority(halt, Some("file.read")).authorize_tool(&ctx, &proposed),
            AuthorityDecision::Deny(AuthorityDenial {
                authority: AuthorityLayer::GiamThi,
                ..
            })
        ));
    }
    for name in [
        None,
        Some("web.search"),
        Some("mcp.call"),
        Some("lsp.query"),
    ] {
        let authority = authority(HaltStatus::Clear, name);
        assert!(matches!(
            authority.authorize_tool(&ctx, &proposed),
            AuthorityDecision::Deny(_)
        ));
        assert!(matches!(
            authority.authorize_approved_tool(&ctx, &proposed),
            AuthorityDecision::Deny(_)
        ));
    }
    assert!(matches!(
        authority(HaltStatus::Clear, Some("file.read")).authorize_tool(&ctx, &proposed),
        AuthorityDecision::Allow { .. }
    ));
}

#[test]
fn live_approval_requires_the_original_payload_and_a_persons_turn() {
    let root = tempfile::tempdir().unwrap();
    let ctx = context(root.path());
    let proposed = call(serde_json::json!({"command":"cargo test"}));
    let authority = YanaAuthorityChain::new(Arc::new(Environment {
        halt: HaltStatus::Clear,
        name: Some("command.execute"),
        require_human: false,
        expected_approval: Some(proposed.clone()),
    }));
    assert!(matches!(
        authority.authorize_tool(&ctx, &proposed),
        AuthorityDecision::HumanApprovalRequired { .. }
    ));
    assert!(matches!(
        authority.authorize_approved_tool(&ctx, &proposed),
        AuthorityDecision::Allow { .. }
    ));
    let changed = call(serde_json::json!({"command":"cargo fmt"}));
    assert!(matches!(
        authority.authorize_approved_tool(&ctx, &changed),
        AuthorityDecision::Deny(_)
    ));
    assert!(matches!(
        authority.authorize_approved_tool(&ctx.for_subagent("agent"), &proposed),
        AuthorityDecision::Deny(_)
    ));
    assert!(matches!(
        authority.authorize_tool(&ctx.for_subagent("human-grant:workspace"), &proposed),
        AuthorityDecision::Deny(_)
    ));
}

#[test]
fn intent_can_only_narrow_and_subagents_do_not_inherit_the_parents_intent() {
    let root = tempfile::tempdir().unwrap();
    let proposed = call(serde_json::json!({}));
    let ctx = context(root.path()).with_intent(IntentDeclaration {
        declared_capabilities: vec!["other".into()],
        declared_scope: vec![],
        declared_reason: "test".into(),
    });
    let child = ctx.for_subagent("agent");
    assert!(child.intent.is_none());
    assert_eq!(ctx.turn_id, child.turn_id);
    assert!(matches!(
        authority(HaltStatus::Clear, Some("file.read")).authorize_tool(&ctx, &proposed),
        AuthorityDecision::HumanApprovalRequired { .. }
    ));
    assert!(matches!(
        authority(HaltStatus::Active, Some("file.read")).authorize_tool(&ctx, &proposed),
        AuthorityDecision::Deny(_)
    ));
}

#[test]
fn protected_aliases_deny_or_ask_and_upper_levels_only_shadow() {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("repo");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("core/conﬁg")).unwrap();
    let trust = outer.path().join("trust");
    let levels = LevelStore::in_trust_store(&trust).unwrap();
    levels
        .write(
            &root,
            ControlLevel::Sandboxed,
            "person",
            chrono::DateTime::UNIX_EPOCH,
        )
        .unwrap();
    let authority = authority(HaltStatus::Clear, Some("file.write")).with_level_store(levels);
    let ctx = context(&root);
    for path in ["Cargo.locK", "DocKerﬁle"] {
        let proposed = call(serde_json::json!({"path": path}));
        assert!(
            matches!(
                authority.authorize_tool(&ctx, &proposed),
                AuthorityDecision::HumanApprovalRequired { shadow: None, .. }
            ),
            "{path}"
        );
    }
    let protected = call(serde_json::json!({"path": "core/conﬁg/core-locK.json"}));
    assert!(matches!(
        authority.authorize_tool(&ctx, &protected),
        AuthorityDecision::Deny(_)
    ));
    let ordinary = call(serde_json::json!({"path":"src/ordinary.rs"}));
    assert!(matches!(
        authority.authorize_tool(&ctx, &ordinary),
        AuthorityDecision::HumanApprovalRequired {
            shadow: Some(_),
            ..
        }
    ));
    let record = fs::read_dir(trust.join("levels"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(record, "{}").unwrap();
    assert!(matches!(
        authority.authorize_tool(&ctx, &ordinary),
        AuthorityDecision::HumanApprovalRequired { shadow: None, .. }
    ));
}
