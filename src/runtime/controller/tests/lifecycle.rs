use super::*;

#[test]
fn allow_executes_with_a_signed_start_then_reports_the_result_and_sums_usage() {
    let f = Fixture::new(Mode::OneTool, allow());
    let TurnOutcome::Completed {
        usage,
        tool_results,
        continuation_messages,
        tool_rounds,
        ..
    } = f.run().unwrap()
    else {
        panic!("turn should complete");
    };
    assert_eq!(f.runs(), 1);
    assert_eq!(tool_rounds, 1);
    assert_eq!((usage.cache_read_tokens, usage.cache_write_tokens), (4, 6));
    assert_eq!(tool_results.len(), 1);
    assert_eq!(
        continuation_messages[2].tool_result.as_ref(),
        tool_results.first()
    );
    assert_eq!(f.executions()[1].outcome, ExecutionOutcome::Success);
}

#[test]
fn deny_ask_and_unadvertised_calls_never_reach_the_executor() {
    let f = Fixture::new(Mode::OneTool, AuthorityDecision::Deny(denial()));
    assert!(
        matches!(f.run().unwrap(), TurnOutcome::Completed { tool_results, .. } if tool_results[0].denied)
    );
    assert_eq!(f.runs(), 0);

    let f = Fixture::new(
        Mode::OneTool,
        AuthorityDecision::HumanApprovalRequired {
            authority: AuthorityLayer::YanaControlPlane,
            reason: "needs approval".into(),
            shadow: None,
            diagnostic: None,
        },
    );
    assert!(matches!(
        f.run().unwrap(),
        TurnOutcome::AwaitingApproval { tool_rounds: 1, .. }
    ));
    assert_eq!(f.runs(), 0);

    let f = Fixture::new(Mode::OneTool, allow());
    let outcome = f
        .engine
        .run(
            f.request().with_tools(vec![]),
            &CancellationToken::default(),
            &mut |_| {},
        )
        .unwrap();
    assert!(
        matches!(outcome, TurnOutcome::Completed { tool_results, .. } if tool_results[0].denied)
    );
    assert_eq!(f.authority.calls.load(Ordering::Relaxed), 0);
    assert_eq!(f.runs(), 0);
}

#[test]
fn a_denied_preflight_stops_before_provider_and_explicit_approval_rechecks_authority() {
    let f = Fixture::configured(Mode::OneTool, allow(), Some(denial()), None, false, false);
    assert!(matches!(f.run(), Err(TurnError::AuthorityDenied { .. })));
    assert_eq!(f.provider.calls.load(Ordering::Relaxed), 0);

    let f = Fixture::new(Mode::OneTool, allow());
    let call = ToolCall {
        id: "live".into(),
        name: "sample".into(),
        arguments_json: "{}".into(),
    };
    let result = f.engine.execute_approved_tool(
        &f.request().context,
        &call,
        &CancellationToken::default(),
        &mut |_| {},
    );
    assert!(matches!(result, Err(TurnError::AuthorityDenied { .. })));
    assert_eq!(f.runs(), 0);
}

#[test]
fn cannot_execute_if_the_decision_or_start_receipt_cannot_be_written() {
    for (name, decision_failure) in [
        ("authority-receipts.jsonl", true),
        ("execution-receipts.jsonl", false),
    ] {
        let f = Fixture::new(Mode::OneTool, allow());
        fs::create_dir_all(f.root.path().join(".yana-ai").join(name)).unwrap();
        let error = f.run().unwrap_err();
        if decision_failure {
            assert!(matches!(error, TurnError::DecisionReceiptFailed(_)));
        } else {
            assert!(matches!(
                error,
                TurnError::ReceiptFailed {
                    tool_ran: false,
                    ..
                }
            ));
        }
        assert_eq!(f.runs(), 0);
    }
}

#[test]
fn the_failed_end_receipt_reports_that_the_tool_ran() {
    let f = Fixture::configured(Mode::OneTool, allow(), None, None, true, false);
    let error = f.run().unwrap_err();
    assert!(matches!(
        error,
        TurnError::ReceiptFailed { tool_ran: true, .. }
    ));
    assert!(error.to_string().contains("the tool ran"));
    assert_eq!(f.runs(), 1);
    assert_eq!(f.provider.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn bounds_tool_rounds_across_a_continuation() {
    let mut f = Fixture::new(Mode::RepeatTool, allow());
    f.engine = f.engine.with_max_tool_rounds(2);
    let result = f.engine.run(
        f.request().with_tool_rounds_completed(1),
        &CancellationToken::default(),
        &mut |_| {},
    );
    assert_eq!(result.unwrap_err(), TurnError::ToolRoundLimit { limit: 2 });
    assert_eq!(f.runs(), 1);
    assert_eq!(f.authority.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn a_shadow_observation_links_to_the_signed_ask_and_never_executes() {
    use crate::runtime::level::{CallFacts, ControlLevel};

    let root = tempfile::tempdir().unwrap();
    let shadow = crate::runtime::ShadowApproval::for_call(
        ControlLevel::SafeCommands,
        &CallFacts {
            capability: "command.execute",
            command: Some("cargo test --literal-argument"),
            path: None,
            root: root.path(),
            sandboxed: true,
        },
    )
    .unwrap();
    let f = Fixture::new(
        Mode::OneTool,
        AuthorityDecision::HumanApprovalRequired {
            authority: AuthorityLayer::YanaControlPlane,
            reason: "approval needed".into(),
            shadow: Some(shadow),
            diagnostic: None,
        },
    );
    assert!(matches!(
        f.run().unwrap(),
        TurnOutcome::AwaitingApproval { .. }
    ));
    assert_eq!(f.runs(), 0);
    let dir = f.root.path().join(".yana-ai");
    let decision: crate::runtime::receipt::AuthorityDecisionReceipt =
        serde_json::from_str(&fs::read_to_string(dir.join("authority-receipts.jsonl")).unwrap())
            .unwrap();
    let text = fs::read_to_string(dir.join("level-shadow.jsonl")).unwrap();
    assert!(!text.contains("--literal-argument"));
    let line: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(line["decision_id"], decision.decision_id);
    assert_eq!(line["level"], 4);
    assert!(decision.sig.is_some());
}

#[test]
fn a_failed_shadow_write_is_reported_to_the_caller() {
    use crate::runtime::level::{CallFacts, ControlLevel};

    let root = tempfile::tempdir().unwrap();
    let shadow = crate::runtime::ShadowApproval::for_call(
        ControlLevel::SafeCommands,
        &CallFacts {
            capability: "command.execute",
            command: Some("cargo test"),
            path: None,
            root: root.path(),
            sandboxed: true,
        },
    )
    .unwrap();
    let f = Fixture::new(
        Mode::OneTool,
        AuthorityDecision::HumanApprovalRequired {
            authority: AuthorityLayer::YanaControlPlane,
            reason: "approval needed".into(),
            shadow: Some(shadow),
            diagnostic: None,
        },
    );
    fs::create_dir_all(f.root.path().join(".yana-ai/level-shadow.jsonl")).unwrap();
    let mut events = Vec::new();
    let outcome = f
        .engine
        .run(f.request(), &CancellationToken::default(), &mut |event| {
            events.push(event)
        })
        .unwrap();
    assert!(matches!(outcome, TurnOutcome::AwaitingApproval { .. }));
    assert!(events.iter().any(|event| matches!(event, RuntimeEvent::Diagnostic { message } if message.contains("could not record the shadow level"))));
}

#[test]
fn an_answer_that_ran_out_of_length_is_reported_as_such() {
    for (mode, expected) in [(Mode::Reply, false), (Mode::LongReply, true)] {
        let outcome = Fixture::new(mode, allow()).run().unwrap();
        assert!(
            matches!(&outcome, TurnOutcome::Completed { cut_off, message, .. }
                if *cut_off == expected && message == "partial complete"),
            "{outcome:?}"
        );
    }
}
