use super::*;
use std::os::unix::fs::{symlink, PermissionsExt};

pub(super) fn executable(directory: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(directory).unwrap();
    let path = directory.join(name);
    fs::write(&path, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn path_filter_and_lookup_exclude_repository_programs() {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let repo = base.join("repo");
    let cwd = repo.join("subdir");
    let repo_bin = repo.join("bin");
    let trusted = base.join("trusted");
    let linked_dir = base.join("linked-dir");
    let linked_programs = base.join("linked-programs");
    fs::create_dir_all(&cwd).unwrap();
    fs::write(repo.join(".git"), "gitdir: elsewhere\n").unwrap();
    let planted = executable(&repo_bin, "tool");
    let expected = executable(&trusted, "tool");
    symlink(&repo_bin, &linked_dir).unwrap();
    fs::create_dir(&linked_programs).unwrap();
    symlink(planted, linked_programs.join("tool")).unwrap();
    let path = std::env::join_paths([
        Path::new(""),
        Path::new("."),
        Path::new("bin"),
        &repo_bin,
        &linked_dir,
        &linked_programs,
        &trusted,
    ])
    .unwrap();

    let bounds = repository_bounds(&cwd, None).unwrap();
    assert_eq!(bounds, repo);
    let dirs = safe_path_dirs(Some(&path), Some(&bounds));
    assert_eq!(dirs, [linked_programs, trusted]);
    assert_eq!(
        resolve_program_in([], Some("tool"), &dirs, Some(&bounds)),
        Some(expected)
    );
    assert_eq!(
        resolve_program_in([], Some("tool"), &dirs[..1], Some(&bounds)),
        None
    );
}

#[test]
fn fixed_paths_win_even_from_the_filesystem_root_or_home() {
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().canonicalize().unwrap();
    fs::create_dir(home.join(".git")).unwrap();
    let project = home.join("project");
    fs::create_dir(&project).unwrap();
    assert_eq!(
        repository_bounds(&project, Some(&home)),
        Some(project.clone())
    );
    let non_executable = home.join("plain");
    fs::write(&non_executable, "plain file").unwrap();
    let first = executable(&home.join("first"), "tool");
    let second = executable(&home.join("second"), "tool");
    let path = std::env::join_paths([home.join("second")]).unwrap();
    for cwd in [Path::new("/"), &home, &project] {
        let bounds = repository_bounds(cwd, Some(&home)).unwrap();
        let dirs = safe_path_dirs(Some(&path), Some(&bounds));
        assert_eq!(dirs.is_empty(), cwd != project);
        let fixed = [
            PathBuf::from("tool"),
            non_executable.clone(),
            first.clone(),
            second.clone(),
        ];
        assert_eq!(
            resolve_program_in(fixed, Some("tool"), &dirs, Some(&bounds)),
            Some(first.clone())
        );
    }
}
