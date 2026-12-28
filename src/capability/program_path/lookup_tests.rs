use super::tests::executable;
use super::*;
use std::os::unix::fs::symlink;

#[test]
fn a_bare_name_is_found_outside_the_project_and_keeps_its_name() {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let repo = base.join("repo");
    let inside = repo.join("node_modules/.bin");
    executable(&inside, "lsp-x");
    let real = executable(&base.join("real"), "multi-call");
    let proxies = base.join("proxies");
    fs::create_dir_all(&proxies).unwrap();
    symlink(real, proxies.join("lsp-x")).unwrap();
    let path = std::env::join_paths([
        Path::new("."),
        Path::new("node_modules/.bin"),
        Path::new(""),
        &inside,
        &base.join("missing"),
        &proxies,
    ])
    .unwrap();
    let found = resolve_program("lsp-x", &repo, Some(&path)).unwrap();
    assert_eq!(found, proxies.join("lsp-x").to_str().unwrap());
    assert_eq!(
        safe_path_var(&path, &repo).unwrap(),
        proxies.into_os_string()
    );

    let only_inside = std::env::join_paths([Path::new("."), &inside]).unwrap();
    let error = resolve_program("lsp-x", &repo, Some(&only_inside)).unwrap_err();
    assert!(error.to_string().contains("not found in PATH"), "{error}");
    assert!(safe_path_var(&only_inside, &repo).is_none());
    assert!(resolve_program("lsp-x", &repo, None).is_err());
}

#[test]
fn a_program_reached_through_the_project_or_not_executable_is_skipped() {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let repo = base.join("repo");
    let planted = executable(&repo.join("bin"), "tool");
    let outside = base.join("outside");
    executable(&outside, "tool");
    let resolve = |dir: &Path| {
        let path = std::env::join_paths([dir]).unwrap();
        resolve_program("tool", &repo, Some(&path))
    };
    assert!(resolve(&outside).is_ok());

    // A link outside the project that leads into it, and one in the project that leads out.
    let linked = base.join("linked");
    fs::create_dir(&linked).unwrap();
    symlink(planted, linked.join("tool")).unwrap();
    assert!(resolve(&linked).is_err());
    symlink(&base, repo.join("exit")).unwrap();
    assert!(resolve(&repo.join("exit/outside")).is_err());
    // The same, with the project named through a link so that the text of the path differs.
    symlink(&repo, base.join("alias")).unwrap();
    assert!(resolve(&base.join("alias/exit/outside")).is_err());

    let plain = base.join("plain");
    fs::create_dir(&plain).unwrap();
    fs::write(plain.join("tool"), "x").unwrap();
    assert!(resolve(&plain).is_err());
}

#[test]
fn absolute_commands_are_kept_and_relative_ones_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let repo = scratch.path().canonicalize().unwrap();
    assert_eq!(resolve_program("/bin/sh", &repo, None).unwrap(), "/bin/sh");
    let path = Some(OsStr::new("/usr/bin:/bin"));
    for relative in ["", ".", "..", "./sh", "bin/sh", "../bin/sh", "C:sh.exe"] {
        assert!(!is_bare_name(relative), "{relative:?}");
        assert!(
            resolve_program(relative, &repo, path).is_err(),
            "{relative:?}"
        );
    }
    for bare in ["npx", "rust-analyzer", "typescript-language-server"] {
        assert!(is_bare_name(bare), "{bare}");
    }
}

#[test]
fn a_subdirectory_belongs_to_its_checkout_but_a_dotfiles_home_claims_no_project() {
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().canonicalize().unwrap();
    fs::create_dir(home.join(".git")).unwrap();
    let checkout = home.join("checkout");
    let sub = checkout.join("sub/dir");
    let plain = home.join("projects/app");
    fs::create_dir_all(checkout.join(".git")).unwrap();
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&plain).unwrap();
    assert_eq!(repository_bounds(&sub, Some(&home)).unwrap(), checkout);
    assert_eq!(repository_bounds(&plain, Some(&home)).unwrap(), plain);
    assert_eq!(repository_bounds(&plain, None).unwrap(), home);
}
