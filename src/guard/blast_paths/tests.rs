use super::*;

fn prot() -> Vec<String> {
    vec!["core/rules".to_string(), ".git".to_string()]
}

#[test]
fn relative_path_is_protected() {
    assert!(protected_hit("core/rules/00-meta.md", &prot()).is_some());
}

#[test]
fn dotdot_path_is_protected() {
    assert!(protected_hit("core/../core/rules/x.md", &prot()).is_some());
}

#[test]
fn absolute_path_under_repo_root_is_protected() {
    // THE BYPASS: the Codespaces reviewer caught this — an absolute path
    // used to slip straight past protected_hit. It must not anymore.
    let _env = env_test_guard();
    std::env::set_var("YANA_REPO_ROOT", "/workspaces/Yana-AI");
    let hit = protected_hit("/workspaces/Yana-AI/core/rules/00-meta.md", &prot());
    std::env::remove_var("YANA_REPO_ROOT");
    assert!(
        hit.is_some(),
        "absolute path under repo root must be blocked"
    );
}

#[test]
fn absolute_path_is_protected_when_the_hook_runs_from_a_subdirectory() {
    let _env = env_test_guard();
    std::env::remove_var("YANA_REPO_ROOT");
    let prior_pwd = std::env::var("PWD").ok();
    let prior_dir = std::env::var("CLAUDE_PROJECT_DIR").ok();
    std::env::set_var("PWD", "/work/repo/src");
    std::env::set_var("CLAUDE_PROJECT_DIR", "/work/repo");
    let hit = protected_hit(
        "/work/repo/.claude/settings.json",
        &[".claude/settings.json".to_string()],
    );
    match prior_pwd {
        Some(v) => std::env::set_var("PWD", v),
        None => std::env::remove_var("PWD"),
    }
    match prior_dir {
        Some(v) => std::env::set_var("CLAUDE_PROJECT_DIR", v),
        None => std::env::remove_var("CLAUDE_PROJECT_DIR"),
    }
    assert!(
        hit.is_some(),
        "the project root, not the shell's cwd, anchors absolute paths"
    );
}

#[test]
fn absolute_path_is_protected_when_the_root_differs_only_in_case() {
    let _env = env_test_guard();
    std::env::set_var("YANA_REPO_ROOT", "/workspaces/Yana-AI");
    let upper = protected_hit("/WORKSPACES/yana-ai/Core/Rules/x.md", &prot());
    let sibling = protected_hit("/WORKSPACES/yana-ai/core/rulesets/x.md", &prot());
    std::env::remove_var("YANA_REPO_ROOT");
    assert!(
        upper.is_some(),
        "a differently cased root must not hide a protected path"
    );
    assert!(
        sibling.is_none(),
        "a sibling directory is still not protected"
    );
}

#[test]
fn absolute_path_via_pwd_fallback_with_symlinked_cwd_is_protected() {
    // THE 2026-07-03 REGRESSION: the test above only ever exercised the
    // YANA_REPO_ROOT override branch, never the default fallback — so it
    // kept passing even after repo_root() started calling
    // std::env::current_dir() (which resolves symlinks) instead of
    // reading $PWD (which doesn't). On macOS, /tmp -> /private/tmp, so
    // any real invocation with cwd under /tmp — including this guard's
    // own bash-driven end-to-end test suite — hit exactly this: raw
    // operand path stayed "/var/folders/.../core/rules/x", repo_root()
    // resolved to "/private/var/folders/.../", strip_prefix failed
    // silently, and the absolute-path bypass was back. This test forces
    // that exact mismatch (a $PWD that isn't what current_dir() would
    // return) without needing an actual symlinked directory on disk.
    let _env = env_test_guard();
    std::env::remove_var("YANA_REPO_ROOT");
    std::env::remove_var("CLAUDE_PROJECT_DIR");
    let prior_pwd = std::env::var("PWD").ok();
    std::env::set_var("PWD", "/var/folders/fake/tmp.abc123");
    let hit = protected_hit(
        "/var/folders/fake/tmp.abc123/core/rules/00-meta.md",
        &prot(),
    );
    match prior_pwd {
        Some(v) => std::env::set_var("PWD", v),
        None => std::env::remove_var("PWD"),
    }
    assert!(
        hit.is_some(),
        "absolute path resolved via $PWD fallback must be blocked"
    );
}

#[test]
fn sibling_dir_is_not_protected() {
    assert!(protected_hit("core/rulesets-public/x", &prot()).is_none());
}

#[test]
fn unrelated_absolute_path_not_treated_as_repo_relative() {
    let _env = env_test_guard();
    std::env::set_var("YANA_REPO_ROOT", "/workspaces/Yana-AI");
    // /etc/passwd is not under the repo and not a protected prefix → no hit
    let hit = protected_hit("/etc/passwd", &prot());
    std::env::remove_var("YANA_REPO_ROOT");
    assert!(hit.is_none());
}

// ── entry_point_hit / entry_point_prefixes (71-entry-point-verify-law) ──

fn entry_points() -> Vec<String> {
    vec!["scripts/yana-rt-wrapper.js".to_string()]
}

#[test]
fn registered_entry_point_is_hit() {
    assert!(entry_point_hit("scripts/yana-rt-wrapper.js", &entry_points()).is_some());
}

#[test]
fn dotdot_path_to_entry_point_is_hit() {
    assert!(entry_point_hit("scripts/../scripts/yana-rt-wrapper.js", &entry_points()).is_some());
}

#[test]
fn absolute_path_to_entry_point_is_hit() {
    let _env = env_test_guard();
    std::env::set_var("YANA_REPO_ROOT", "/workspaces/Yana-AI");
    let hit = entry_point_hit(
        "/workspaces/Yana-AI/scripts/yana-rt-wrapper.js",
        &entry_points(),
    );
    std::env::remove_var("YANA_REPO_ROOT");
    assert!(hit.is_some());
}

#[test]
fn sibling_script_is_not_hit() {
    assert!(entry_point_hit("scripts/other-wrapper.js", &entry_points()).is_none());
}

#[test]
fn bin_yana_is_registered_entry_point() {
    assert!(entry_point_hit("bin/yana", &entry_point_prefixes()).is_some());
}

#[test]
fn npm_install_js_is_registered_entry_point() {
    assert!(entry_point_hit("scripts/npm-install.js", &entry_point_prefixes()).is_some());
}

#[test]
fn unrelated_file_is_not_hit() {
    assert!(entry_point_hit("src/main.rs", &entry_points()).is_none());
}

#[test]
fn env_extension_adds_entry_point() {
    let _env = env_test_guard();
    std::env::set_var(
        "YANA_ENTRY_POINT_PATHS",
        "scripts/other-wrapper.sh:bin/cli.js",
    );
    let points = entry_point_prefixes();
    std::env::remove_var("YANA_ENTRY_POINT_PATHS");
    assert!(points.iter().any(|p| p == "scripts/yana-rt-wrapper.js"));
    assert!(points.iter().any(|p| p == "scripts/other-wrapper.sh"));
    assert!(points.iter().any(|p| p == "bin/cli.js"));
}
