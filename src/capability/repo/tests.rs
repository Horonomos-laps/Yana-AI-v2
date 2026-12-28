//! Tests for `repo.rs` — split into its own file purely for the repo's
//! 300-line file-length limit (loaded via `#[path]` from `repo.rs`, still
//! logically `capability::repo::tests`).

use super::*;
use std::fs;

fn tmp_repo(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yana-capability-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn denies_path_escape() {
    let root = tmp_repo("escape");
    let outside = root
        .parent()
        .unwrap()
        .join(format!("outside-{}", uuid::Uuid::new_v4()));
    fs::write(&outside, "secret").unwrap();
    let req = format!("../{}", outside.file_name().unwrap().to_string_lossy());
    assert!(resolve_existing(&root, &req).is_err());
    fs::remove_file(outside).ok();
    fs::remove_dir_all(root).ok();
}
#[test]
fn tree_and_search_work() {
    let root = tmp_repo("tree");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "const TOKEN_BUDGET: usize = 1;").unwrap();
    assert!(repo_tree(&root, ".", 2).unwrap().contains("src/lib.rs"));
    assert!(search_code(&root, ".", "token_budget")
        .unwrap()
        .contains("TOKEN_BUDGET"));
    fs::remove_dir_all(root).ok();
}

#[test]
fn read_observation_and_mcp_envelope_share_one_implementation() {
    let root = tmp_repo("read");
    fs::write(root.join("a.txt"), "hello").unwrap();
    let observation = read_file_observation(&root, "a.txt").unwrap();
    assert_eq!(observation.path, "a.txt");
    assert_eq!(observation.size_bytes, 5);
    assert_eq!(observation.content, "hello");

    let envelope: serde_json::Value =
        serde_json::from_str(&read_file(&root, "a.txt").unwrap()).unwrap();
    assert_eq!(envelope["capability"], "repo.read");
    assert_eq!(envelope["data"]["path"], "a.txt");
    assert_eq!(envelope["data"]["size_bytes"], 5);
    assert_eq!(envelope["data"]["content"], "hello");
    assert_eq!(envelope["truncated"], false);
    fs::remove_dir_all(root).ok();
}

#[test]
fn read_rejects_dotdot_escape() {
    let root = tmp_repo("read-dotdot");
    let outside = root
        .parent()
        .unwrap()
        .join(format!("outside-{}.txt", uuid::Uuid::new_v4()));
    fs::write(&outside, "secret").unwrap();
    let requested = format!("../{}", outside.file_name().unwrap().to_string_lossy());
    assert!(matches!(
        read_file_observation(&root, &requested),
        Err(CapabilityError::PathEscape { .. })
    ));
    fs::remove_file(outside).ok();
    fs::remove_dir_all(root).ok();
}

#[test]
fn read_rejects_oversized_file() {
    let root = tmp_repo("read-errors");
    fs::write(
        root.join("big.txt"),
        vec![b'x'; (MAX_READ_BYTES + 1) as usize],
    )
    .unwrap();
    assert!(matches!(
        read_file_observation(&root, "big.txt"),
        Err(CapabilityError::TooLarge { .. })
    ));
    fs::remove_dir_all(root).ok();
}

#[test]
fn read_missing_file_is_a_clean_error() {
    let root = tmp_repo("read-missing");
    assert!(matches!(
        read_file_observation(&root, "missing.txt"),
        Err(CapabilityError::NotFound { .. })
    ));
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[test]
fn read_rejects_symlink_escape() {
    let root = tmp_repo("symlink");
    let outside = root
        .parent()
        .unwrap()
        .join(format!("outside-{}.txt", uuid::Uuid::new_v4()));
    fs::write(&outside, "secret").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("escape.txt")).unwrap();
    assert!(read_file_observation(&root, "escape.txt").is_err());
    fs::remove_file(outside).ok();
    fs::remove_dir_all(root).ok();
}

#[test]
fn search_rejects_empty_query() {
    let root = tmp_repo("search-empty");
    assert!(matches!(
        search_code(&root, ".", "  "),
        Err(CapabilityError::InvalidInput { .. })
    ));
    fs::remove_dir_all(root).ok();
}

#[test]
fn search_results_are_sorted_and_relative_and_say_when_they_were_cut() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["b.txt", "a.txt"] {
        fs::write(dir.path().join(name), "needle\n").unwrap();
    }
    let search = || -> serde_json::Value {
        serde_json::from_str(&search_code(dir.path(), ".", "NEEDLE").unwrap()).unwrap()
    };
    let found = search();
    assert_eq!(found["data"]["matches"][0]["path"], "a.txt");
    assert_eq!(found["data"]["matches"][1]["path"], "b.txt");
    assert_eq!(found["truncated"], false);

    fs::write(
        dir.path().join("a.txt"),
        "needle\n".repeat(MAX_SEARCH_RESULTS - 1),
    )
    .unwrap();
    assert_eq!(
        search()["truncated"],
        false,
        "exactly the limit is complete"
    );
    fs::write(
        dir.path().join("a.txt"),
        "needle\n".repeat(MAX_SEARCH_RESULTS),
    )
    .unwrap();
    let cut = search();
    assert_eq!(cut["truncated"], true);
    assert_eq!(
        cut["data"]["matches"].as_array().unwrap().len(),
        MAX_SEARCH_RESULTS
    );
}

#[test]
fn the_tree_skips_generated_folders_and_stops_at_the_depth() {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["node_modules/x", ".git/hooks", "a/b/c"] {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    let tree: serde_json::Value =
        serde_json::from_str(&repo_tree(dir.path(), ".", 1).unwrap()).unwrap();
    let paths: Vec<PathBuf> = tree["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["path"].as_str().unwrap().into())
        .collect();
    assert_eq!(paths, [PathBuf::from("a"), Path::new("a").join("b")]);
}

#[cfg(unix)]
#[test]
fn search_and_tree_do_not_follow_links_out_of_the_project() {
    let outer = tempfile::tempdir().unwrap();
    let root = outer.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(outer.path().join("private")).unwrap();
    fs::write(outer.path().join("private/s.txt"), "needle").unwrap();
    std::os::unix::fs::symlink(outer.path().join("private"), root.join("link")).unwrap();
    assert!(!search_code(&root, ".", "needle").unwrap().contains("s.txt"));
    assert!(!repo_tree(&root, ".", 5).unwrap().contains("s.txt"));
    assert!(search_code(&root, "link", "needle").is_err());
}

#[cfg(unix)]
#[test]
fn a_link_that_stays_in_the_project_can_be_read_through() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("docs/a.txt"), "needle").unwrap();
    std::os::unix::fs::symlink("docs", dir.path().join("alias")).unwrap();
    std::os::unix::fs::symlink("docs/a.txt", dir.path().join("b.txt")).unwrap();
    for path in ["alias/a.txt", "b.txt"] {
        assert_eq!(
            read_file_observation(dir.path(), path).unwrap().content,
            "needle"
        );
    }
    assert!(search_code(dir.path(), "alias", "needle")
        .unwrap()
        .contains("a.txt"));
    assert!(search_code(dir.path(), "b.txt", "needle")
        .unwrap()
        .contains("a.txt"));
}

/// Between the check and the read, a folder becomes a link to one outside the project.
#[cfg(unix)]
#[test]
fn reading_does_not_follow_a_folder_swapped_after_the_check() {
    use crate::capability::swap_point::run_at;
    type Read = fn(&Path) -> Result<String, CapabilityError>;
    let read: [Read; 4] = [
        |root| read_file(root, "docs/a.txt"),
        |root| search_code(root, "docs", "private"),
        |root| search_code(root, "docs/a.txt", "private"),
        |root| repo_tree(root, "docs", 2),
    ];
    for read in read {
        let outer = tempfile::tempdir().unwrap();
        let (root, outside) = (outer.path().join("repo"), outer.path().join("outside"));
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(root.join("docs/a.txt"), "public").unwrap();
        fs::write(outside.join("a.txt"), "private words").unwrap();
        fs::write(outside.join("only-outside"), "").unwrap();
        let folder = root.join("docs");
        run_at(At::ReadResolved, move || {
            fs::rename(&folder, folder.with_extension("moved")).unwrap();
            std::os::unix::fs::symlink(outside, &folder).unwrap();
        });
        let result = read(&root);
        assert!(root.join("docs").is_symlink(), "the hook ran");
        if let Ok(text) = result {
            assert!(
                !text.contains("private words") && !text.contains("only-outside"),
                "{text}"
            );
        }
    }
}
