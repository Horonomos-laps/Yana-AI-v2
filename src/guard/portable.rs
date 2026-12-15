//! Platform-independent destructive-command judgment.
//!
//! This module contains no filesystem, process, or host-policy checks. Both
//! the native guard and the WASM surface compile this exact source.

#[path = "portable/tokens.rs"]
mod tokens;

use std::sync::LazyLock;
pub(crate) use tokens::{is_git_force, is_git_push_to_main, is_git_reset_hard, is_rm_rf};

/// (pattern, case_insensitive, deny reason) — ported 1:1 from the grep -E /
/// grep -qiE checks in core/hooks/guard-destructive.sh, same wording.
/// `git reset --hard` and direct push-to-main moved OUT of this table (see
/// `is_git_reset_hard` / `is_git_push_to_main` below) once the -C/global-opt
/// bypass fix (2026-07-10) needed the same tokenizing approach `is_rm_rf`/
/// `is_git_force` already used — a plain regex can't skip an arbitrary git
/// global option before the subcommand. The two checks left here (destructive
/// SQL, npm publish) have no known tokenizing-bypass, so plain regex is fine.
fn destructive_patterns() -> [(&'static str, &'static str); 2] {
    [
        (
            // (?i) = case-insensitive, matches the original's `grep -qiE`
            r"(?i)\b(DROP\s+(TABLE|DATABASE|SCHEMA)|TRUNCATE\s+TABLE)\b",
            "Blocked: destructive SQL (DROP TABLE / TRUNCATE) detected. Database migrations must be reversible. Use ALTER/soft-delete patterns and ask the human to confirm schema drops.",
        ),
        (
            r"npm\s+publish|yarn\s+publish|pnpm\s+publish",
            "Blocked: publishing to npm requires explicit human approval. Ask the human to run this command manually.",
        ),
    ]
}

// PERFORMANCE FIX (2026-07-11, requested independently by both the human
// reviewer and code-auditor's review of the MCP coverage change): every
// regex below used to be compiled fresh via `regex::Regex::new(...)` on
// every single call — and cmd_destructive() now calls into this check
// pipeline once per MCP candidate string (previously once per invocation
// total), multiplying the redundant compile cost. `LazyLock` (stable since
// Rust 1.80, no new dependency needed) compiles each pattern exactly once
// per process and reuses it for every subsequent call. All `.unwrap()`s
// here are over this file's own fixed, hand-written pattern strings — never
// user/attacker-controlled input — so a compile failure would only ever be
// a bug in this file, not a runtime possibility worth handling gracefully.
static RE_GIT_OR_RM: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\b(git|rm)\b").unwrap());
static RE_ADJACENT_VAR_SPLICE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"[A-Za-z]\$\{?[A-Za-z_][A-Za-z0-9_]*\}?[A-Za-z]").unwrap());
static RE_BRACE_EXPANSION: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\{[^{}]*,[^{}]*\}").unwrap());
// Inline-script bypass detection (2026-07-24 finding, ported 1:1 from
// core/hooks/guard-destructive.sh — see that file's matching comment for
// the full writeup, including the verified live bypass this closes: bash
// and Rust must stay in sync). Coarse, non-tokenized substring/regex
// checks against the raw command text — content inside a quoted -c/-e
// argument isn't shell syntax, so the token-precise checks above (is_rm_rf
// et al.) never see it as a real "rm" token in the first place.
//
// SECURITY FIX (2026-07-24, round 2 — caught by security-auditor
// adversarial review of round 1; same three findings as
// core/hooks/guard-destructive.sh's matching comment, ported here to keep
// bash and Rust in sync): all five patterns now case-insensitive (`(?i)`)
// — `Python3 -c "..."` and an inner-payload-only-capitalized `os.system('RM
// -RF ...')` both bypassed round 1 on this repo's own case-insensitive
// Darwin filesystem. `bash|sh|zsh` added to the interpreter alternation —
// `bash -c "..."`'s argument is real shell syntax, not a harder evasion
// than python/node/ruby/perl, and was omitted from round 1 entirely.
// `git clean -f` added to the OR-list below (round 1 only checked rm-rf,
// SQL DROP/TRUNCATE, git push --force, git reset --hard).
static RE_INLINE_SCRIPT_INTERPRETER: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\b(python3?|node|ruby|perl|bash|sh|zsh)\b[^|;&]*(-c|-e|--eval)\b")
        .unwrap()
});
static RE_INLINE_RM_RF: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\brm\b[^|;&]*(-[a-zA-Z]*r[a-zA-Z]*f[a-zA-Z]*|-[a-zA-Z]*f[a-zA-Z]*r[a-zA-Z]*|--recursive|--force)").unwrap()
});
static RE_INLINE_GIT_FORCE_PUSH: LazyLock<regex::Regex> = LazyLock::new(|| {
    // A single leading (?i) applies to the whole pattern including branches
    // after a top-level `|` (regex crate's own documented behavior,
    // confirmed live during code-auditor review) -- a second (?i) on the
    // right branch was redundant, not a scoping bug, removed for clarity.
    regex::Regex::new(
        r"(?i)\bgit\b[^|;&]*\bpush\b[^|;&]*--force|\bgit\b[^|;&]*--force[^|;&]*\bpush\b",
    )
    .unwrap()
});
static RE_INLINE_GIT_RESET_HARD: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)\bgit\b[^|;&]*\breset\b[^|;&]*--hard").unwrap());
static RE_INLINE_GIT_CLEAN_FORCE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\bgit\b[^|;&]*\bclean\b[^|;&]*(-[a-zA-Z]*f[a-zA-Z]*|--force)").unwrap()
});
// Same pattern as destructive_patterns()'s DROP/TRUNCATE entry — a separate
// named regex rather than indexing into DESTRUCTIVE_PATTERNS_COMPILED[0],
// so this check doesn't silently break if that array is ever reordered.
static RE_INLINE_SQL_DESTRUCTIVE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\b(DROP\s+(TABLE|DATABASE|SCHEMA)|TRUNCATE\s+TABLE)\b").unwrap()
});
// SECURITY FIX (2026-09-16, targeted hardening review item 4): `eval "rm -rf
// ..."` was a documented-but-unclosed gap in the round-2 fix above -- `eval`
// is a shell builtin, not an interpreter binary, so it never matched
// RE_INLINE_SCRIPT_INTERPRETER, and it takes no -c/-e/--eval flag at all
// (its entire argument IS the script). Ported 1:1 alongside
// core/hooks/guard-destructive.sh's matching fix -- bash and Rust must stay
// in sync, same as every other check in this file.
static RE_INLINE_EVAL: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"(?i)\beval\b").unwrap());
static DESTRUCTIVE_PATTERNS_COMPILED: LazyLock<Vec<(regex::Regex, &'static str)>> =
    LazyLock::new(|| {
        destructive_patterns()
            .into_iter()
            .map(|(pattern, reason)| {
                (
                    regex::Regex::new(pattern).expect(
                        "destructive_patterns() must contain only valid, fixed regex strings",
                    ),
                    reason,
                )
            })
            .collect()
    });

/// True if `cmd` contains a `$VAR`/`${VAR}` reference glued directly between
/// two letters with no separating whitespace (e.g. `git${IFS}push`),
/// alongside a git/rm invocation. Ported 1:1 from the round-3 "suspicious
/// variable-splice" check in guard-destructive.sh: a real shell expands
/// `$IFS` to a space before tokenizing, so `git${IFS}push` executes as
/// `git push` — one opaque token to every whitespace-based check above.
/// This shape has no legitimate use in an ordinary command, so denying
/// outright on it (rather than trying to resolve what it expands to) costs
/// nothing real.
pub(crate) fn has_adjacent_variable_splice(cmd: &str) -> bool {
    if !RE_GIT_OR_RM.is_match(cmd) {
        return false;
    }
    RE_ADJACENT_VAR_SPLICE.is_match(cmd)
}

/// True if `cmd` contains a brace-expansion pattern (e.g. `{a,b}`) alongside
/// a git/rm invocation. Ported 1:1 from the round-4 "suspicious
/// brace-expansion" check: `rm -{rf,} /path` expands, before this guard
/// ever sees it, into the two real arguments `-rf` and `-` — i.e. the
/// actual command executed is `rm -rf - /path`. Brace expansion is a
/// distinct pre-tokenizing phase `strip_tok()` can't fix, so this denies
/// outright on the shape instead of reimplementing bash's expansion
/// algorithm.
pub(crate) fn has_brace_expansion(cmd: &str) -> bool {
    if !RE_GIT_OR_RM.is_match(cmd) {
        return false;
    }
    RE_BRACE_EXPANSION.is_match(cmd)
}

/// Split a command line on shell chain/pipe operators (; && || |) so flags
/// from one command in a chain can't leak into the check for a different
/// command (e.g. "ls -r x && curl -f y" must not look like "rm -rf").
///
/// SECURITY FIX (2026-07-10, caught by security-auditor review of the
/// global-opt/quoting/expansion fix): the `else` branch used to advance `i`
/// by a flat 1 byte regardless of the current character's width. `&cmd[i..]`
/// panics if `i` isn't on a UTF-8 char boundary, and a raw `+= 1` lands
/// mid-character on ANY multi-byte UTF-8 input — Vietnamese diacritics, an
/// em dash, curly quotes, CJK, emoji. `git commit -m "note — done"` panicked
/// unconditionally, with no git/rm gate protecting it (unlike
/// `has_adjacent_variable_splice`/`has_brace_expansion`, which check first
/// and use regex `is_match` only, so they were never at risk). `main.rs`'s
/// panic hook exits 1 on an uncaught panic — outside this hook's documented
/// 0/2 exit contract (core/hooks/CLAUDE.md), an unpredictable failure mode
/// for a guard whose whole job is failing closed. Fix: advance by the
/// current character's full UTF-8 byte length, which always lands back on a
/// valid boundary, instead of a flat 1.
pub(crate) fn split_segments(cmd: &str) -> Vec<&str> {
    let mut segs = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < cmd.len() {
        let rest = &cmd[i..];
        if rest.starts_with("&&") || rest.starts_with("||") {
            segs.push(&cmd[start..i]);
            i += 2;
            start = i;
        } else if rest.starts_with(';') || rest.starts_with('|') {
            segs.push(&cmd[start..i]);
            i += 1;
            start = i;
        } else {
            let ch_len = rest.chars().next().map(char::len_utf8).unwrap_or(1);
            i += ch_len;
        }
    }
    segs.push(&cmd[start..]);
    segs
}

/// Runs the full destructive-command check pipeline against a single
/// candidate string, returning the deny reason if any check matches.
/// Order matches guard-destructive.sh exactly: the two deny-outright shape
/// checks (variable-splice, brace-expansion) run first, since they catch
/// expansions that would otherwise defeat every tokenizing check below by
/// producing a different opaque token here than the real argv a shell
/// builds. Extracted out of `cmd_destructive()` so it can be called once per
/// MCP candidate and once for the primary Bash command, unchanged either
/// way — this is the whole point of the design: zero changes to 4-rounds-
/// of-adversarial-review detection logic.
/// True if `command` invokes an interpreter with an inline script
/// (-c/-e/--eval) whose raw text contains a destructive pattern. See the
/// static regexes above and core/hooks/guard-destructive.sh's matching
/// comment for the full writeup of the bypass this closes.
fn has_inline_script_bypass(command: &str) -> bool {
    if !RE_INLINE_SCRIPT_INTERPRETER.is_match(command) {
        return false;
    }
    RE_INLINE_RM_RF.is_match(command)
        || RE_INLINE_SQL_DESTRUCTIVE.is_match(command)
        || RE_INLINE_GIT_FORCE_PUSH.is_match(command)
        || RE_INLINE_GIT_RESET_HARD.is_match(command)
        || RE_INLINE_GIT_CLEAN_FORCE.is_match(command)
}

/// True if `command` invokes the `eval` builtin whose raw text contains a
/// destructive pattern. Same five destructive-pattern regexes as
/// `has_inline_script_bypass()`, gated on `eval` instead of an interpreter
/// invocation -- see that function's doc comment and this file's matching
/// static regex comment for why `eval` needed a separate check.
fn has_eval_bypass(command: &str) -> bool {
    if !RE_INLINE_EVAL.is_match(command) {
        return false;
    }
    RE_INLINE_RM_RF.is_match(command)
        || RE_INLINE_SQL_DESTRUCTIVE.is_match(command)
        || RE_INLINE_GIT_FORCE_PUSH.is_match(command)
        || RE_INLINE_GIT_RESET_HARD.is_match(command)
        || RE_INLINE_GIT_CLEAN_FORCE.is_match(command)
}

/// `pub`, not the module-private default this function had until Program J's
/// Phase 9 spike (docs/programs/PROGRAM-J-SKELETON.md) needed to call it from
/// `src/mcp.rs` without going through `dispatch()`/`cmd_destructive()` (both
/// route to `std::process::exit()` — `dispatch()` calls it directly,
/// `cmd_destructive()` returns the code `dispatch()` then exits with — fatal
/// either way if invoked from a long-running server process; see Phase 3's
/// Architecture section for why this exact function, not those two, is the
/// real MCP integration point).
pub fn check_command(command: &str) -> Option<&'static str> {
    if has_adjacent_variable_splice(command) {
        return Some(
            "Blocked: command contains a variable reference glued directly between two letters (e.g. word${VAR}word) with no separating whitespace, alongside a git/rm invocation. This guard cannot safely verify commands using this pattern. Run the command without adjacent-letter variable splicing, or ask the human to confirm.",
        );
    }
    if has_brace_expansion(command) {
        return Some(
            "Blocked: command contains a brace-expansion pattern (e.g. {a,b}) alongside a git/rm invocation. This guard cannot safely verify commands using this pattern — brace expansion generates new arguments before any guard sees them. Run the command without brace expansion, or ask the human to confirm.",
        );
    }

    if is_rm_rf(command) {
        return Some(
            "Blocked: 'rm -rf' (recursive + force, any flag spelling) is irreversible. Use targeted 'rm' with explicit paths, or ask the human to confirm first.",
        );
    }
    if is_git_force(command, "push") {
        return Some(
            "Blocked: 'git push --force' (any flag spelling) is not allowed. The orchestrator pushes branches; force-pushing risks overwriting shared history.",
        );
    }
    if is_git_reset_hard(command) {
        return Some("Blocked: 'git reset --hard' discards uncommitted work irreversibly. Use 'git stash' or commit before resetting.");
    }
    if is_git_force(command, "clean") {
        return Some("Blocked: 'git clean -f' (any flag spelling) permanently deletes untracked files. Ask the human to confirm before running this.");
    }
    if is_git_push_to_main(command) {
        return Some(
            "Blocked: direct push to main/master. Create a feature branch and open a PR instead.",
        );
    }

    for (re, reason) in DESTRUCTIVE_PATTERNS_COMPILED.iter() {
        // Each pattern string embeds its own (?i) where the original bash
        // check used `grep -qiE` (pattern 6 only) — Regex::new respects that
        // inline flag, so no case-insensitive builder option is needed here.
        if re.is_match(command) {
            return Some(reason);
        }
    }

    if has_inline_script_bypass(command) {
        return Some(
            "Blocked: command invokes an interpreter (python/node/ruby/perl/bash/sh/zsh) with an inline script (-c/-e/--eval) whose content appears to contain a destructive pattern (rm -rf, DROP TABLE/TRUNCATE, git push --force, git reset --hard, or git clean -f). This guard cannot safely verify commands embedded inside interpreter scripts. Run the destructive operation directly (not wrapped in an inline script), or ask the human to confirm.",
        );
    }
    if has_eval_bypass(command) {
        return Some(
            "Blocked: command uses 'eval' whose argument appears to contain a destructive pattern (rm -rf, DROP TABLE/TRUNCATE, git push --force, git reset --hard, or git clean -f). eval executes its argument as a real shell command, so this guard cannot let it through unchecked. Run the destructive operation directly (not wrapped in eval), or ask the human to confirm.",
        );
    }

    None
}
