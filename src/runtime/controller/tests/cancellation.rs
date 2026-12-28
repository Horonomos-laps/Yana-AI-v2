use super::*;

#[test]
fn cancellation_during_authority_decision_prevents_execution() {
    let token = CancellationToken::default();
    let f = Fixture::configured(
        Mode::OneTool,
        allow(),
        None,
        Some(token.clone()),
        false,
        false,
    );
    let outcome = f.engine.run(f.request(), &token, &mut |_| {}).unwrap();
    assert!(matches!(outcome, TurnOutcome::Cancelled { .. }));
    assert_eq!(f.authority.calls.load(Ordering::Relaxed), 1);
    assert_eq!(f.runs(), 0);
    assert!(!execution_log(f.root.path()).exists());
}

#[test]
fn cancellation_after_signed_start_prevents_execution_and_closes_the_record() {
    let f = Fixture::new(Mode::OneTool, allow());
    let token = CancellationToken::default();
    let result = f.engine.run(f.request(), &token, &mut |event| {
        if matches!(event, RuntimeEvent::ToolStarted { .. }) {
            token.cancel();
        }
    });
    assert!(matches!(result, Ok(TurnOutcome::Cancelled { .. })));
    assert_eq!(f.runs(), 0);
    let outcomes: Vec<_> = f
        .executions()
        .into_iter()
        .map(|record| record.outcome)
        .collect();
    assert_eq!(
        outcomes,
        [ExecutionOutcome::Started, ExecutionOutcome::Cancelled]
    );
}

#[test]
fn cancellation_preserves_streamed_text_and_stops_tool_proposals_even_through_failover() {
    for mode in [Mode::IgnoreCallbackError, Mode::Reply] {
        for failover in [false, true] {
            let f = Fixture::configured(mode, allow(), None, None, false, failover);
            let token = CancellationToken::default();
            let mut events = Vec::new();
            let outcome = f
                .engine
                .run(f.request(), &token, &mut |event| {
                    if matches!(event, RuntimeEvent::TextDelta(_)) {
                        token.cancel();
                    }
                    events.push(event);
                })
                .unwrap();
            assert!(matches!(outcome, TurnOutcome::Cancelled { partial } if partial == "partial"));
            assert!(
                matches!(events.last(), Some(RuntimeEvent::Cancelled { partial }) if partial == "partial")
            );
            assert!(!events.iter().any(|event| matches!(
                event,
                RuntimeEvent::Error { .. } | RuntimeEvent::ToolRequested(_)
            )));
            assert_eq!(f.authority.calls.load(Ordering::Relaxed), 0);
            assert_eq!(f.runs(), 0);
        }
    }
}
