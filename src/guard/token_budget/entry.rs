use super::{run_critical_section, TokenBudgetParams};
use crate::guard::HookEvent;
use std::io::Read;

fn env_str(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

// BUG FIX (2026-09-05): `tool` here only ever came from the `--tool` CLI
// flag (never passed by the real call site — core/hooks/token-budget-guard.sh
// execs straight into `yana-rt guard token-budget` with no arguments) or the
// `CLAUDE_TOOL_NAME` env var (never set by Claude Code's PreToolUse hook
// contract, which passes tool_name on stdin as JSON instead). Both were
// reliably absent, so every invocation resolved to "unknown" — the exact
// same false-positive-lockout bug fixed in the bash/node fallback earlier
// today, just reintroduced on the Rust fast path that actually executes
// whenever `yana-rt` is on PATH (confirmed live: it is, and this path is
// what ran). Mirrors `cmd_destructive`'s stdin-JSON parsing above.
fn read_tool_name_from_stdin() -> Option<String> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).ok()?;
    let event: HookEvent = serde_json::from_str(&buf).ok()?;
    if event.tool_name.is_empty() {
        None
    } else {
        Some(event.tool_name)
    }
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

pub fn cmd_token_budget(tool: Option<String>) -> i32 {
    if std::env::var("YANA_BUDGET_BYPASS").ok().as_deref() == Some("1") {
        println!("[token-budget-guard] BYPASS active");
        return 0;
    }

    let project_root = match crate::flock_v1::project_root_from_env() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("[token-budget-guard] {error:#}");
            return 1;
        }
    };
    let default_budget = project_root.join("core/memory/L2_session/token-budget.json");
    let default_circuit = project_root.join("core/memory/L2_session/circuit-state.json");
    let budget_path = std::env::var("YANA_TOKEN_BUDGET")
        .unwrap_or_else(|_| default_budget.to_string_lossy().into_owned());
    let circuit_path = std::env::var("YANA_CIRCUIT_STATE")
        .unwrap_or_else(|_| default_circuit.to_string_lossy().into_owned());
    let max_loop_tokens = env_u64("YANA_MAX_LOOP_TOKENS", 50_000);
    let max_attempts = env_u64("YANA_MAX_FIX_ATTEMPTS", 5);
    let cooldown_seconds = env_u64("YANA_CIRCUIT_COOLDOWN", 60);
    let log_file = env_str("YANA_LOG", "/tmp/yana-ai-audit.log");
    let fast_tier_model = env_str("YANA_FAST_TIER_MODEL", "claude-haiku-4-5-20251001");

    let tool_name = tool
        .or_else(read_tool_name_from_stdin)
        .or_else(|| std::env::var("CLAUDE_TOOL_NAME").ok())
        .unwrap_or_else(|| "unknown".to_string());

    // ADR-008 — the entire read(budget+circuit) -> decide -> write unit
    // below is one locked critical section, keyed on budget_path. This is
    // the file core/hooks/risk-scorer.sh (Python) also writes on the same
    // PreToolUse event, with no prior coordination between the two; and
    // this Rust path is what most invocations actually hit (the bash/node
    // script execs straight into it whenever yana-rt is on PATH — see
    // core/hooks/token-budget-guard.sh's own comment), so locking only
    // the bash/node fallback would leave the cross-language race open in
    // the common case. On a lock timeout, degrade to running unlocked
    // rather than hard-blocking the tool call over a budget-tracking
    // hook's own contention — this hook's own long-standing convention
    // (see the `2>/dev/null || true` pattern throughout the original bash
    // script) is to fail open on infrastructure problems, not to let them
    // block real work.
    let params = TokenBudgetParams {
        tool_name: &tool_name,
        budget_path: &budget_path,
        circuit_path: &circuit_path,
        max_loop_tokens,
        max_attempts,
        cooldown_seconds,
        log_file: &log_file,
        fast_tier_model: &fast_tier_model,
    };
    match crate::flock_v1::with_lock(
        "key/state/token-budget.json",
        &project_root,
        std::time::Duration::from_secs(10),
        || run_critical_section(&params),
    ) {
        Ok(code) => code,
        Err(lock_err) => {
            eprintln!("[token-budget-guard] lock unavailable: {lock_err:#}");
            1
        }
    }
}
