//! Path resolution for the blast-radius guard.
//!
//! Split out of blast_radius.rs so that file stays under the repo's 300-line
//! limit (agent-code-constraints.md), and so the protected-path matching — the
//! security-critical part — is isolated and unit-testable on its own.
//!
//! The job here is to defeat the absolute-path bypass: a protected prefix like
//! `core/rules` must match whether the agent writes `core/rules/x`,
//! `./core/../core/rules/x`, or the fully-qualified
//! `/workspaces/Yana-AI/core/rules/x`. We do that by reducing every operand to
//! a single canonical *repo-relative* form before comparing.

use super::same_name::{folded, folded_path, relative_by_identity};
use std::path::{Component, Path, PathBuf};

/// Repo root used to strip absolute paths back to repo-relative form.
/// Order: YANA_REPO_ROOT (tests, odd layouts), then CLAUDE_PROJECT_DIR (set by
/// Claude Code to the project root, so it stays right after the agent runs
/// `cd src`), then the current working directory.
///
/// Reads $PWD, not std::env::current_dir() — this was the absolute-path
/// bypass regression (2026-07-03): current_dir() calls getcwd(), which
/// resolves symlinks and returns the *physical* path, while a command's raw
/// operand is whatever the caller typed (the *logical* path). On any system
/// where part of the cwd is a symlink — every macOS run of this guard's own
/// test suite, since /tmp -> /private/tmp there, and potentially real repo
/// checkouts on iCloud Desktop sync or similar — repo_root() would resolve
/// to /private/var/... while an absolute operand stayed /var/..., the
/// strip_prefix below would never match, and the operand would fall through
/// to the raw-absolute-path comparison, which a relative protected prefix
/// like "core/rules" can never match. $PWD is what the shell's `cd` set it
/// to, unresolved — the same logical form a typed command path would use.
pub(super) fn repo_root() -> PathBuf {
    std::env::var("YANA_REPO_ROOT")
        .or_else(|_| std::env::var("CLAUDE_PROJECT_DIR"))
        .or_else(|_| std::env::var("PWD"))
        .map(PathBuf::from)
        .ok()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Reduce an operand to a canonical repo-relative path string for comparison.
///
/// Steps: lexically fold `.`/`..`, then — if the result is absolute — strip the
/// repo-root prefix so an absolute path lands in the same namespace as a
/// relative one. An absolute path that is NOT under the repo root is returned
/// as-is (still absolute), so something like `/etc/passwd` won't silently be
/// treated as repo-relative.
pub(super) fn repo_relative(raw: &str) -> String {
    let path = lexical_fold(Path::new(raw));

    if path.is_absolute() {
        let root = lexical_fold(&repo_root());
        if let Ok(stripped) = path.strip_prefix(&root) {
            return stripped.to_string_lossy().into_owned();
        }
        // Case-insensitive file systems accept `/HOME/User/Repo/...` for the
        // real root, so retry with both sides folded. The caller folds the
        // rest of the comparison anyway.
        if let Ok(stripped) = folded_path(&path).strip_prefix(folded_path(&root)) {
            return stripped.to_string_lossy().into_owned();
        }
        if let Some(stripped) = relative_by_identity(&path, &root) {
            return stripped.to_string_lossy().into_owned();
        }
    }
    path.to_string_lossy().into_owned()
}

/// Lexically normalize `.` and `..` without touching the filesystem, so
/// `core/../core/rules` collapses to `core/rules`. Does not resolve symlinks
/// (we want a string-level guard that doesn't depend on what exists on disk).
pub(super) fn lexical_fold(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Does this operand resolve inside any protected prefix? Returns the prefix.
///
/// Matching is on a path-segment boundary so `core/rules` flags
/// `core/rules/x` but not a sibling `core/rulesets-public/x`. Both the raw and
/// the repo-relative forms are checked, so a relative path with no repo root
/// configured still works.
pub fn protected_hit(raw: &str, protected: &[String]) -> Option<String> {
    let rel = repo_relative(raw);
    for p in protected {
        // As a file system that ignores case compares names.
        let prefix = folded(p);
        if matches_prefix(&folded(&rel), &prefix) || matches_prefix(&folded(raw), &prefix) {
            return Some(p.clone());
        }
    }
    None
}

fn matches_prefix(candidate: &str, prefix: &str) -> bool {
    candidate == prefix || candidate.starts_with(&format!("{prefix}/"))
}

/// Repo-relative paths registered as fragile entry points — see
/// core/rules/71-entry-point-verify-law.md. A syntactic mistake in one of
/// these can break the whole tool (not just degrade a code path), so edits
/// require an independent verify-agent exec pass, not just a diff review.
/// Extend via YANA_ENTRY_POINT_PATHS (colon-separated) without recompiling.
pub fn entry_point_prefixes() -> Vec<String> {
    let mut v = vec![
        "scripts/yana-rt-wrapper.js".to_string(),
        // Same npm-bin-linked, shebang-at-byte-0 fragility as
        // yana-rt-wrapper.js's two incidents (71-entry-point-verify-law.md)
        // — bin/yana is the primary `yana-ai` CLI entry point itself.
        "bin/yana".to_string(),
        "scripts/npm-install.js".to_string(),
    ];
    if let Ok(extra) = std::env::var("YANA_ENTRY_POINT_PATHS") {
        v.extend(extra.split(':').filter(|s| !s.is_empty()).map(String::from));
    }
    v
}

/// Does this operand match a registered entry-point file? Reuses the same
/// repo-relative normalization as `protected_hit`.
pub fn entry_point_hit(raw: &str, entry_points: &[String]) -> Option<String> {
    let rel = repo_relative(raw);
    for p in entry_points {
        // matches_prefix already covers the exact-match case internally
        // (candidate == prefix), so no separate `rel == *p` check is needed.
        if matches_prefix(&rel, p) || matches_prefix(raw, p) {
            return Some(p.clone());
        }
    }
    None
}

/// Serializes tests that mutate process-wide env vars (YANA_REPO_ROOT, PWD,
/// YANA_ENTRY_POINT_PATHS). `cargo test` runs tests on parallel threads that
/// share one environment, so an unguarded set_var/remove_var pair races with
/// the same pair in another test. CI hid this with --test-threads=1.
#[cfg(test)]
pub(crate) fn env_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // A test that panicked while holding the lock poisons it; the env vars it
    // left behind are reset by the next holder, so the poison is safe to ignore.
    ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests;
