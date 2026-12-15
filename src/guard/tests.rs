use super::*;

// ── Regression tests for the 2026-07-08 bypass fix ──────────────────────
// Each of these commands is functionally identical to a form the old
// single-regex check caught, differing only in flag spelling. Verified
// as real bypasses against the pre-fix code (empirically, via bash
// equivalents) before this fix — not hypothetical.

#[test]
fn rm_rf_combined_still_blocked() {
    assert!(is_rm_rf("rm -rf /tmp/x"));
    assert!(is_rm_rf("rm -fr /tmp/x"));
    assert!(is_rm_rf("rm -Rf /tmp/x"));
}

#[test]
fn rm_rf_long_form_bypass_fixed() {
    assert!(is_rm_rf("rm --recursive --force /tmp/x"));
    assert!(is_rm_rf("rm --force --recursive /tmp/x"));
}

#[test]
fn rm_rf_separated_short_flags_bypass_fixed() {
    assert!(is_rm_rf("rm -r -f /tmp/x"));
    assert!(is_rm_rf("rm -f -r /tmp/x"));
}

#[test]
fn rm_rf_mixed_form_bypass_fixed() {
    assert!(is_rm_rf("rm --recursive -f /tmp/x"));
    assert!(is_rm_rf("rm -r --force /tmp/x"));
}

#[test]
fn rm_recursive_alone_not_blocked() {
    // -r without -f is not silent/irreversible in the same way — matches
    // the original rule's intent of requiring BOTH, not just recursion.
    assert!(!is_rm_rf("rm -r /tmp/x"));
    assert!(!is_rm_rf("rm -f /tmp/x"));
    assert!(!is_rm_rf("rm /tmp/x"));
}

#[test]
fn rm_rf_in_chain_still_caught_unrelated_not_flagged() {
    assert!(is_rm_rf("cd /tmp && rm -rf x"));
    assert!(is_rm_rf("echo hi; rm -rf /tmp/x"));
    // A short "-r" on one command and unrelated "-f" on another, joined
    // by a chain operator, must NOT be treated as one rm -rf.
    assert!(!is_rm_rf("ls -r foo && curl -f url"));
}

#[test]
fn git_push_force_combined_short_flags_bypass_fixed() {
    assert!(is_git_force("git push -uf origin main", "push"));
    assert!(is_git_force("git push -fu origin main", "push"));
}

#[test]
fn git_push_force_original_forms_still_blocked() {
    assert!(is_git_force("git push --force origin main", "push"));
    assert!(is_git_force("git push -f origin main", "push"));
    assert!(is_git_force("git push --force-with-lease", "push"));
}

#[test]
fn git_push_without_force_allowed() {
    assert!(!is_git_force("git push origin main", "push"));
}

#[test]
fn git_clean_force_flag_order_bypass_fixed() {
    assert!(is_git_force("git clean -df", "clean"));
    assert!(is_git_force("git clean -xdf", "clean"));
}

#[test]
fn git_clean_force_original_forms_still_blocked() {
    assert!(is_git_force("git clean -f", "clean"));
    assert!(is_git_force("git clean -fd", "clean"));
}

#[test]
fn git_clean_dry_run_allowed() {
    assert!(!is_git_force("git clean -n", "clean"));
}

// ── Regression tests for the 2026-07-10 global-opt/quoting/expansion
// bypass fix — one test per case in core/tests/hooks/run-hook-tests.sh
// that was failing against this module before this fix (verified via
// `bash core/tests/hooks/run-hook-tests.sh` showing 13 FAILs, all in
// guard-destructive.sh, none in any other hook).

#[test]
fn dash_c_global_opt_no_longer_bypasses_push_force() {
    assert!(is_git_force(
        "git -C /tmp/x push --force origin main",
        "push"
    ));
}

#[test]
fn dash_c_global_opt_no_longer_bypasses_clean_force() {
    assert!(is_git_force("git -C /tmp/x clean -f", "clean"));
}

#[test]
fn dash_c_global_opt_no_longer_bypasses_push_to_main() {
    assert!(is_git_push_to_main("git -C /tmp/x push origin main"));
}

#[test]
fn dash_c_global_opt_no_longer_bypasses_reset_hard() {
    assert!(is_git_reset_hard("git -C /tmp/x reset --hard HEAD~1"));
}

#[test]
fn dash_c_legit_usage_still_allowed() {
    assert!(!is_git_force("git -C /tmp/x status", "push"));
    assert!(!is_git_push_to_main("git -C /tmp/x log --oneline -5"));
}

#[test]
fn unlisted_global_opt_no_longer_bypasses_push_force() {
    assert!(is_git_force(
        "git --super-prefix /tmp/x push --force origin main",
        "push"
    ));
}

#[test]
fn unlisted_global_opt_no_longer_bypasses_clean_force() {
    assert!(is_git_force("git --super-prefix /tmp/x clean -fd", "clean"));
}

#[test]
fn quoted_subcommand_token_no_longer_bypasses() {
    assert!(is_git_force(r#"git "push" --force origin main"#, "push"));
}

#[test]
fn backslash_escaped_subcommand_token_no_longer_bypasses() {
    assert!(is_git_force(r"git \push --force origin main", "push"));
}

#[test]
fn quoted_force_flag_still_blocked() {
    assert!(is_git_force(
        r#"git push "--force" origin feature-branch"#,
        "push"
    ));
}

#[test]
fn quoted_rm_flag_token_no_longer_bypasses() {
    assert!(is_rm_rf(r#"rm "-rf" /tmp/x"#));
}

#[test]
fn ifs_spliced_subcommand_denied_outright() {
    assert!(has_adjacent_variable_splice(
        "git${IFS}push --force origin main"
    ));
}

#[test]
fn ifs_spliced_rm_flag_denied_outright() {
    assert!(has_adjacent_variable_splice("rm${IFS}-rf /tmp/x"));
}

#[test]
fn env_var_prefixed_git_command_not_flagged_as_splice() {
    // Normal `VAR=val cmd` prefix has a space before "git" — not the
    // no-whitespace adjacent-letter shape this check targets.
    assert!(!has_adjacent_variable_splice(
        "GIT_AUTHOR_NAME=x git commit -m test"
    ));
}

#[test]
fn unrelated_adjacent_splice_without_git_or_rm_allowed() {
    assert!(!has_adjacent_variable_splice("echo a${b}c"));
}

#[test]
fn ansi_c_quoted_subcommand_no_longer_bypasses() {
    assert!(is_git_force("git $'push' --force origin main", "push"));
}

#[test]
fn ansi_c_quoted_force_flag_still_blocked() {
    assert!(is_git_force(
        "git push $'--force' origin feature-branch",
        "push"
    ));
}

#[test]
fn brace_expansion_alongside_rm_denied_outright() {
    assert!(has_brace_expansion("rm -{rf,} /tmp/x"));
}

#[test]
fn unrelated_brace_expansion_without_git_or_rm_allowed() {
    assert!(!has_brace_expansion("echo file.{js,ts}"));
}

#[test]
fn reset_hard_still_blocked_without_global_opt() {
    assert!(is_git_reset_hard("git reset --hard"));
    assert!(!is_git_reset_hard("git reset"));
    assert!(!is_git_reset_hard("git reset --soft HEAD~1"));
}

#[test]
fn push_to_main_still_blocked_without_global_opt() {
    assert!(is_git_push_to_main("git push origin main"));
    assert!(is_git_push_to_main("git push master"));
    assert!(!is_git_push_to_main("git push origin feature-branch"));
}

// ── Regression tests for the 2026-07-10 UTF-8 panic fix in
// split_segments(). Before this fix, any multi-byte UTF-8 byte anywhere
// in the command string (Vietnamese diacritics, an em dash, curly
// quotes, CJK, emoji) caused an unconditional panic — with no git/rm
// gate protecting it, unlike the variable-splice/brace-expansion checks.
// These use `std::panic::catch_unwind` to assert on the actual outcome
// rather than just "didn't crash the test process."

fn does_not_panic(f: impl FnOnce() -> bool + std::panic::UnwindSafe) -> bool {
    std::panic::catch_unwind(f).unwrap_or_else(|_| panic!("guard function panicked"))
}

#[test]
fn vietnamese_text_in_benign_command_does_not_panic() {
    assert!(!does_not_panic(|| is_rm_rf("echo \"xin chào thế giới\"")));
    assert!(!does_not_panic(|| is_git_force(
        "git commit -m \"sửa lỗi\"",
        "push"
    )));
}

#[test]
fn em_dash_in_git_commit_message_does_not_panic() {
    // The exact shape the security-auditor review flagged: an em dash
    // inside a git commit message, alongside a real git invocation.
    // The second segment genuinely does push to main, so the correct
    // (non-panicking) outcome is `true`, not merely "didn't crash."
    assert!(does_not_panic(|| is_git_push_to_main(
        "git commit -m \"note — done\" && git push origin main"
    )));
}

#[test]
fn destructive_command_with_vietnamese_text_still_denied() {
    assert!(does_not_panic(|| is_rm_rf(
        "rm -rf /tmp/x # xóa thư mục tạm"
    )));
}

#[test]
fn cjk_and_emoji_in_command_does_not_panic() {
    assert!(!does_not_panic(|| is_rm_rf("echo \"你好 🎉\"")));
}

// ── Regression test for the 2026-07-10 malformed-JSON fail-open fix.
// cmd_destructive() itself reads stdin, so it isn't unit-tested directly
// here (see core/tests/hooks/run-hook-tests.sh for the integration-level
// stdin-driven tests) — this covers the JSON-parsing decision in
// isolation, matching the exact type cmd_destructive() deserializes to.

#[test]
fn malformed_json_is_rejected_not_silently_defaulted() {
    let result: Result<HookEvent, _> = serde_json::from_str("not valid json{{{");
    assert!(result.is_err());
}

#[test]
fn empty_json_object_parses_to_empty_command() {
    let event: HookEvent = serde_json::from_str("{}").unwrap();
    assert!(event.tool_input.get("command").is_none());
    assert_eq!(event.tool_name, "");
}

#[test]
fn hook_event_parses_tool_name_and_arbitrary_tool_input_shape() {
    // tool_input is now a raw Value (not a fixed {command} struct) so it
    // can hold whatever shape an MCP server's tool_input actually has.
    let event: HookEvent =
        serde_json::from_str(r#"{"tool_name":"mcp__x__y","tool_input":{"cmd":"ls"}}"#).unwrap();
    assert_eq!(event.tool_name, "mcp__x__y");
    assert_eq!(
        event.tool_input.get("cmd").and_then(|v| v.as_str()),
        Some("ls")
    );
}
