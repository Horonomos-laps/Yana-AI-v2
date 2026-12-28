use super::*;

#[test]
fn status_and_literal_diff_work_from_a_repository_subfolder() {
    let repo = Repo::init();
    let child = repo.root.join("child");
    fs::create_dir(&child).unwrap();
    fs::write(child.join("file"), "before\n").unwrap();
    fs::write(repo.root.join("sibling"), "before\n").unwrap();
    repo.snapshot();
    fs::write(child.join("file"), "child change\n").unwrap();
    fs::write(repo.root.join("sibling"), "sibling change\n").unwrap();

    let (status, _) = repo
        .observe(&child, &["status", "--porcelain=v2"], 8192)
        .unwrap();
    // Git names files from the folder it was asked about.
    let names: Vec<_> = status
        .lines()
        .filter_map(|line| line.split(' ').next_back())
        .collect();
    assert_eq!(names, ["file", "../sibling"]);
    let diff = super::diff(&child, false, Some("file"), |root, args, limit| {
        repo.observe(root, args, limit)
    })
    .unwrap();
    assert!(diff.contains("child change"));
    assert!(!diff.contains("sibling"));
}

#[test]
fn worktree_uses_its_own_head_and_index_with_common_packed_refs_and_objects() {
    let repo = Repo::init();
    fs::write(repo.root.join("file"), "before\n").unwrap();
    repo.snapshot();
    let linked = repo.root.with_file_name("linked");
    repo.fixture_git(&[
        "worktree",
        "add",
        "-qb",
        "linked-branch",
        linked.to_str().unwrap(),
    ]);
    repo.fixture_git(&["pack-refs", "--all"]);
    fs::write(linked.join("file"), "staged in the worktree\n").unwrap();
    repo.fixture_git(&["-C", linked.to_str().unwrap(), "add", "file"]);

    let (status, _) = repo
        .observe(&linked, &["status", "--porcelain=v2", "--branch"], 8192)
        .unwrap();
    assert!(status.contains("branch.head linked-branch") && status.contains("1 M."));
    let (diff, _) = repo.observe(&linked, &["diff", "--cached"], 8192).unwrap();
    assert!(diff.contains("-before\n") && diff.contains("+staged in the worktree\n"));
    assert!(!repo.status().unwrap().contains("1 M."));
}

#[test]
fn a_worktree_pointer_is_believed_only_when_the_repository_points_back() {
    let repo = Repo::init();
    fs::write(repo.root.join("file"), "x\n").unwrap();
    repo.snapshot();
    let linked = repo.root.with_file_name("linked");
    repo.fixture_git(&["worktree", "add", "-qb", "side", linked.to_str().unwrap()]);
    let pointer = fs::read(linked.join(".git")).unwrap();
    let stranger = repo.root.with_file_name("stranger");
    fs::create_dir(&stranger).unwrap();
    fs::write(stranger.join(".git"), &pointer).unwrap();
    let error = repo.observe(&stranger, &["status"], 8192).unwrap_err();
    assert!(error.to_string().contains("do not point at each other"));

    // The same with an own directory that is not one of the repository's worktrees.
    let own = repo.home.join("own");
    fs::create_dir(&own).unwrap();
    let write = |name: &str, target: PathBuf| {
        fs::write(own.join(name), format!("{}\n", target.display())).unwrap();
    };
    write("commondir", repo.root.join(".git"));
    write("gitdir", stranger.join(".git"));
    fs::write(own.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(
        stranger.join(".git"),
        format!("gitdir: {}\n", own.display()),
    )
    .unwrap();
    let error = repo.observe(&stranger, &["status"], 8192).unwrap_err();
    assert!(error.to_string().contains("do not point at each other"));
}

#[test]
fn the_search_for_a_repository_stops_at_home() {
    let repo = Repo::init();
    let home = repo.root.join("home");
    let project = home.join("project");
    fs::create_dir_all(&project).unwrap();
    let status = |home: &Path| {
        let policy = Policy::new(home, &repo.scratch, vec![]).unwrap();
        view::observe(&project, &["status"], 8192, &policy, OsStr::new(PATH))
    };
    assert!(status(&repo.home).is_ok());
    let error = status(&home).unwrap_err().to_string();
    assert!(error.contains("no Git repository"), "{error}");
}

#[test]
fn redirected_metadata_and_object_alternates_are_refused() {
    let repo = Repo::init();
    let alternate = repo.root.join(".git/objects/info/alternates");
    fs::write(alternate, repo.home.as_os_str().as_encoded_bytes()).unwrap();
    let error = repo.status().unwrap_err().to_string();
    assert!(error.contains("unsupported Git metadata"), "{error}");

    let redirected = Repo::new();
    fs::write(
        redirected.root.join(".git"),
        format!("gitdir: {}\n", repo.root.join(".git").display()),
    )
    .unwrap();
    assert!(redirected.status().is_err());
}
