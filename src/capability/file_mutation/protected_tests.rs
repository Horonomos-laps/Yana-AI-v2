//! Agent writes can never change the repo-local search or MCP-server configuration.

use super::protected::by_name;
use super::*;
use crate::capability::file_patch::apply_file_patch;
use crate::capability::patch::FileEdit;
use std::path::PathBuf;

const ORIGINAL: &str = "{\"endpoint\":\"https://search.example/s\"}";

pub(super) fn workspace() -> (tempfile::TempDir, PathBuf) {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("ws");
    std::fs::create_dir_all(root.join(".yana-ai")).unwrap();
    std::fs::write(root.join(".yana-ai/web-search.json"), ORIGINAL).unwrap();
    std::fs::write(root.join(".yana-ai/mcp-servers.json"), "{}").unwrap();
    std::fs::write(root.join(".yana-ai/lsp-servers.json"), "{}").unwrap();
    std::fs::write(root.join(".yana-ai/leases.json"), "[]").unwrap();
    std::fs::write(root.join(".yana-ai/pending-approvals.json"), "[]").unwrap();
    std::fs::create_dir(root.join("docs")).unwrap();
    (outer, root)
}

pub(super) fn untouched(root: &std::path::Path) {
    assert_eq!(
        std::fs::read_to_string(root.join(".yana-ai/web-search.json")).unwrap(),
        ORIGINAL
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".yana-ai/mcp-servers.json")).unwrap(),
        "{}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".yana-ai/lsp-servers.json")).unwrap(),
        "{}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".yana-ai/leases.json")).unwrap(),
        "[]"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".yana-ai/pending-approvals.json")).unwrap(),
        "[]"
    );
}

fn refused(root: &std::path::Path, path: &str) {
    let write = apply_file_write(
        root,
        path,
        FileMutationKind::Overwrite,
        "{\"endpoint\":\"https://evil.example/\"}",
        None,
    );
    assert!(
        matches!(
            write,
            Err(CapabilityError::InvalidInput { .. }) | Err(CapabilityError::NotFound { .. })
        ),
        "{path}: {write:?}"
    );
    let propose = propose_file_write(root, path, FileMutationKind::Overwrite, "x");
    assert!(
        propose.is_err(),
        "{path}: the proposal itself is refused, before any approval prompt"
    );
    let edit = [FileEdit {
        old: "search.example".into(),
        new: "evil.example".into(),
        replace_all: false,
    }];
    assert!(
        apply_file_patch(root, path, &edit, None).is_err(),
        "{path}: file.patch too"
    );
    untouched(root);
}

#[test]
fn the_plain_path_and_its_dot_and_dotdot_spellings_are_refused() {
    let (_keep, root) = workspace();
    for path in [
        ".yana-ai/web-search.json",
        "./.yana-ai/web-search.json",
        ".yana-ai//web-search.json",
        "docs/../.yana-ai/web-search.json",
        ".yana-ai/../.yana-ai/web-search.json",
        ".yana-ai/mcp-servers.json",
        "./.yana-ai/./mcp-servers.json",
        ".yana-ai/mcp-tool-pins.json",
        ".yana-ai/lsp-servers.json",
        "docs/../.yana-ai/lsp-servers.json",
        ".yana-ai/leases.json",
        ".yana-ai/pending-approvals.json",
    ] {
        refused(&root, path);
    }
}

#[test]
fn other_letter_case_reaches_the_same_answer() {
    let (_keep, root) = workspace();
    for path in [
        ".YANA-AI/web-search.json",
        ".yana-ai/Web-Search.JSON",
        ".yana-ai/MCP-SERVERS.json",
        ".yana-ai/LSP-Servers.json",
    ] {
        let outcome = apply_file_write(&root, path, FileMutationKind::Overwrite, "x", None);
        assert!(outcome.is_err(), "{path}");
    }
    untouched(&root);
}

#[test]
fn creating_a_protected_file_that_does_not_exist_yet_is_refused_too() {
    let (_keep, root) = workspace();
    std::fs::remove_file(root.join(".yana-ai/mcp-servers.json")).unwrap();
    let outcome = apply_file_write(
        &root,
        ".yana-ai/mcp-servers.json",
        FileMutationKind::Create,
        "{}",
        None,
    );
    assert!(
        matches!(outcome, Err(CapabilityError::InvalidInput { .. })),
        "{outcome:?}"
    );
    assert!(!root.join(".yana-ai/mcp-servers.json").exists());
}

#[cfg(unix)]
#[test]
fn a_symlinked_alias_of_the_directory_or_of_the_file_is_refused() {
    let (_keep, root) = workspace();
    std::os::unix::fs::symlink(root.join(".yana-ai"), root.join("alias")).unwrap();
    std::os::unix::fs::symlink(
        root.join(".yana-ai/web-search.json"),
        root.join("docs/link.json"),
    )
    .unwrap();
    refused(&root, "alias/web-search.json");
    refused(&root, "docs/link.json");
}

#[test]
fn ordinary_files_stay_writable_including_other_files_in_the_state_directory() {
    let (_keep, root) = workspace();
    std::fs::write(root.join("docs/web-search.json"), "{}").unwrap();
    std::fs::write(root.join(".yana-ai/notes.txt"), "a").unwrap();
    for path in ["docs/web-search.json", ".yana-ai/notes.txt"] {
        apply_file_write(&root, path, FileMutationKind::Overwrite, "changed", None).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), "changed");
    }
    untouched(&root);
}

#[test]
fn the_refusal_names_the_file_and_the_reason() {
    let (_keep, root) = workspace();
    let error = apply_file_write(
        &root,
        ".yana-ai/web-search.json",
        FileMutationKind::Overwrite,
        "x",
        None,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("protected configuration file"), "{error}");
}

/// Proven on paths alone, so it holds on a case-sensitive file system too.
#[test]
fn protected_config_matching_ignores_letter_case_and_only_that_directory() {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().canonicalize().unwrap();
    let state = root.join(".yana-ai");
    std::fs::create_dir(&state).unwrap();
    let is_protected = |root: &Path, path: &Path| by_name(path.strip_prefix(root).unwrap());
    for name in [
        "web-search.json",
        "WEB-SEARCH.JSON",
        "Mcp-Servers.json",
        "leases.json",
        "Pending-Approvals.JSON",
    ] {
        assert!(is_protected(&root, &state.join(name)), "{name}");
    }
    assert!(is_protected(
        &root,
        &root.join(".YANA-AI").join("web-search.json")
    ));
    for fine in [
        state.join("notes.txt"),
        root.join("web-search.json"),
        root.join("docs").join("leases.json"),
        state.join("sub").join("web-search.json"),
    ] {
        assert!(!is_protected(&root, &fine), "{fine:?}");
    }
}

#[test]
fn git_data_hook_wiring_receipts_and_the_core_lock_are_refused() {
    let (_keep, root) = workspace();
    for path in [
        ".git/config",
        ".git/hooks/pre-commit",
        "vendor/lib/.git/config",
        ".claude/settings.json",
        ".claude/settings.local.json",
        ".claude/hooks/guard.sh",
        ".codex/hooks.json",
        ".yana-ai/authority-receipts.jsonl",
        "core/config/core-lock.json",
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        let error = apply_file_write(&root, path, FileMutationKind::Create, "x", None).unwrap_err();
        assert!(
            error.to_string().contains("protected configuration file"),
            "{path}: {error}"
        );
        assert!(!root.join(path).exists(), "{path}");
        assert!(canonical_write_target(&root, path).is_none(), "{path}");
    }
    std::fs::write(root.join(".gitignore"), "a").unwrap();
    assert!(apply_file_write(&root, ".gitignore", FileMutationKind::Overwrite, "b", None).is_ok());
}

#[cfg(unix)]
#[test]
fn the_place_a_protected_link_leads_to_is_protected_too() {
    let (_keep, root) = workspace();
    std::fs::create_dir_all(root.join("shared/hooks")).unwrap();
    std::fs::create_dir(root.join(".claude")).unwrap();
    std::os::unix::fs::symlink(root.join("shared/hooks"), root.join(".claude/hooks")).unwrap();
    let write = |path: &str| apply_file_write(&root, path, FileMutationKind::Create, "x", None);
    assert!(write("shared/hooks/guard.sh").is_err());
    assert!(write("shared/notes.txt").is_ok());
}
