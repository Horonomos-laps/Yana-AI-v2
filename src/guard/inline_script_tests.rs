use super::check_command;

// ── Regression tests for the 2026-07-24 inline-script bypass fix ────────
// Verified as a real, live bypass before this fix (both this Rust path
// and core/hooks/guard-destructive.sh's bash path): every check above
// tokenizes on shell whitespace, and content inside a quoted -c/-e
// argument to python/node/ruby/perl isn't shell syntax at all, so
// `os.system('rm -rf ...')` never produced a bare "rm" token.

#[test]
fn python_c_rm_rf_bypass_now_blocked() {
    assert!(check_command("python3 -c \"import os; os.system('rm -rf /tmp/x')\"").is_some());
    assert!(check_command("python -c \"import os; os.system('rm -rf /tmp/x')\"").is_some());
}

#[test]
fn node_e_rm_rf_bypass_now_blocked() {
    assert!(
        check_command("node -e \"require('child_process').execSync('rm -rf /tmp/x')\"").is_some()
    );
}

#[test]
fn ruby_e_and_perl_e_rm_rf_bypass_now_blocked() {
    assert!(check_command("ruby -e \"system('rm -rf /tmp/x')\"").is_some());
    assert!(check_command("perl -e \"system('rm -rf /tmp/x')\"").is_some());
}

#[test]
fn python_c_drop_table_bypass_now_blocked() {
    assert!(check_command("python3 -c \"cursor.execute('DROP TABLE users')\"").is_some());
}

#[test]
fn python_c_git_force_push_bypass_now_blocked() {
    assert!(check_command("python3 -c \"os.system('git push --force origin main')\"").is_some());
}

#[test]
fn python_c_git_reset_hard_bypass_now_blocked() {
    assert!(check_command("python3 -c \"os.system('git reset --hard HEAD~5')\"").is_some());
}

#[test]
fn benign_inline_scripts_not_blocked() {
    // Real interpreter -c/-e usage with no destructive pattern anywhere
    // in the script text must stay allowed — this fix is deliberately
    // coarse (substring/regex, not a real interpreter-language parser)
    // and must not turn every inline script into a denial.
    assert!(check_command("python3 -c \"print('hello world')\"").is_none());
    assert!(check_command("python3 -c \"import json; print(json.dumps({'a': 1}))\"").is_none());
    assert!(check_command("node -e \"console.log('hi')\"").is_none());
    assert!(check_command("python3 -c \"print('please remove the file manually')\"").is_none());
    assert!(
        check_command("python3 -c \"import os.path; print(os.path.exists('/tmp'))\"").is_none()
    );
}

#[test]
fn interpreter_without_inline_flag_not_affected() {
    // `python3 script.py` (no -c/-e) is running a real file Yana AI's
    // other tooling can review — this fix must not touch that case.
    assert!(check_command("python3 script.py").is_none());
    assert!(check_command("node index.js").is_none());
}

// ── Round 2 (2026-07-24) — security-auditor adversarial review of round 1
// found all three of these as live bypasses of round 1's own new check,
// on this repo's own Darwin dev machine (case-insensitive filesystem
// resolves `Python3`/`RM` to the real binaries).

#[test]
fn capitalized_interpreter_name_no_longer_bypasses() {
    assert!(check_command("Python3 -c \"import os; os.system('rm -rf /tmp/x')\"").is_some());
}

#[test]
fn capitalized_inner_payload_no_longer_bypasses() {
    assert!(check_command("python3 -c \"import os; os.system('RM -RF /tmp/x')\"").is_some());
}

#[test]
fn bash_c_and_sh_c_inline_rm_rf_now_blocked() {
    assert!(check_command("bash -c \"rm -rf /tmp/x\"").is_some());
    assert!(check_command("sh -c \"rm -rf /tmp/x\"").is_some());
}

#[test]
fn git_clean_force_inside_interpreter_now_blocked() {
    assert!(check_command("python3 -c \"import os; os.system('git clean -fdx')\"").is_some());
}

// SECURITY FIX (2026-09-16, targeted hardening review item 4): `eval` is
// a shell builtin, not an interpreter binary -- it never matched
// RE_INLINE_SCRIPT_INTERPRETER's `\b(python3?|node|...)\b` alternation,
// and it takes no -c/-e/--eval flag at all. Live-verified as a real
// bypass before this fix (exit 0 through both the bash hook and this
// Rust fast path); these are the regression tests for the fix, mirroring
// the same five destructive patterns already covered for -c/-e/--eval.
#[test]
fn eval_rm_rf_now_blocked() {
    assert!(check_command("eval \"rm -rf /tmp/x\"").is_some());
}

#[test]
fn eval_git_push_force_now_blocked() {
    assert!(check_command("eval \"git push --force origin main\"").is_some());
}

#[test]
fn eval_git_reset_hard_now_blocked() {
    assert!(check_command("eval \"git reset --hard HEAD~5\"").is_some());
}

#[test]
fn eval_git_clean_force_now_blocked() {
    assert!(check_command("eval \"git clean -fdx\"").is_some());
}

#[test]
fn eval_drop_table_now_blocked() {
    assert!(check_command("eval \"echo 'DROP TABLE users;' | psql\"").is_some());
}

#[test]
fn eval_capitalized_payload_still_blocked() {
    assert!(check_command("eval \"RM -RF /tmp/x\"").is_some());
}

#[test]
fn eval_with_no_destructive_pattern_not_a_false_positive() {
    assert!(check_command("eval \"echo hello world\"").is_none());
}

// Adversarial follow-up from the independent security review of the
// eval fix above (2026-09-16): a destructive payload split across a
// literal newline inside the eval'd string. The bash fallback path in
// core/hooks/guard-destructive.sh (only reached when no compiled
// yana-rt is on PATH) is confirmed vulnerable to this -- `grep` there
// evaluates each line of a multi-line `echo` independently, so `rm`
// and `-rf` on separate lines never satisfy the same `[^|;&]*` bridge.
// This Rust path does not have that limitation: `regex`'s default
// (?s)-less negated character class `[^|;&]` still matches `\n`, so
// the whole command is scanned as one buffer regardless of embedded
// newlines. This test locks that in for the path that's actually used
// in practice (guard-destructive.sh execs into a compiled yana-rt
// whenever one is present).
#[test]
fn eval_with_destructive_payload_split_across_a_newline_still_blocked() {
    assert!(check_command("eval \"rm \\\n-rf /tmp/x\"").is_some());
}
