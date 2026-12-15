use super::*;

/// Regression test for the 2026-08-09 fix: a circuit-OPEN decision
/// must return exit 2 (the only code Claude Code's PreToolUse hook
/// contract recognizes as "deny"), not a plain `1` that gets treated
/// as a hook error and lets the tool call through anyway. Exercises
/// `run_critical_section` directly, bypassing the flock-v1 lock
/// wrapper in `cmd_token_budget` (that lock's own file-based state is
/// environment-dependent and orthogonal to this exit-code contract).
#[test]
fn circuit_open_denies_with_exit_2() {
    let dir = std::env::temp_dir().join(format!("yana-token-budget-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let budget_path = dir.join("budget.json");
    let circuit_path = dir.join("circuit.json");

    std::fs::write(
        &budget_path,
        r#"{"total_tokens_used":0,"loop_attempts":{}}"#,
    )
    .unwrap();
    let now_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let circuit_json = json!({
        "circuits": {
            "Bash": { "state": "open", "opened_at_epoch": now_epoch }
        }
    });
    std::fs::write(&circuit_path, circuit_json.to_string()).unwrap();

    let log_path = dir.join("audit.log");
    let params = TokenBudgetParams {
        tool_name: "Bash",
        budget_path: budget_path.to_str().unwrap(),
        circuit_path: circuit_path.to_str().unwrap(),
        max_loop_tokens: 50_000,
        max_attempts: 5,
        cooldown_seconds: 60,
        log_file: log_path.to_str().unwrap(),
        fast_tier_model: "claude-haiku-4-5-20251001",
    };

    let code = run_critical_section(&params);
    assert_eq!(
        code, 2,
        "circuit-open must return exit 2 (deny), not {code}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// Same bug, other branch: a loop-count trip (circuit going from
/// closed to open on THIS call, not already open) also used to
/// `return 1` instead of denying with exit 2.
#[test]
fn circuit_trigger_denies_with_exit_2() {
    let dir = std::env::temp_dir().join(format!(
        "yana-token-budget-test-trigger-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let budget_path = dir.join("budget.json");
    let circuit_path = dir.join("circuit.json");

    // loop_attempts already at the max_attempts threshold -> this call
    // is the one that trips the circuit from closed to open.
    std::fs::write(
        &budget_path,
        r#"{"total_tokens_used":0,"loop_attempts":{"Bash":5}}"#,
    )
    .unwrap();
    std::fs::write(&circuit_path, r#"{"circuits":{}}"#).unwrap();

    let log_path = dir.join("audit.log");
    let params = TokenBudgetParams {
        tool_name: "Bash",
        budget_path: budget_path.to_str().unwrap(),
        circuit_path: circuit_path.to_str().unwrap(),
        max_loop_tokens: 50_000,
        max_attempts: 5,
        cooldown_seconds: 60,
        log_file: log_path.to_str().unwrap(),
        fast_tier_model: "claude-haiku-4-5-20251001",
    };

    let code = run_critical_section(&params);
    assert_eq!(
        code, 2,
        "circuit-trigger must return exit 2 (deny), not {code}"
    );

    std::fs::remove_dir_all(&dir).ok();
}
