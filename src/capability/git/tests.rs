use super::*;
use crate::capability::command_isolation::Policy;
use std::{
    ffi::{OsStr, OsString},
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
};

const PATH: &str = "/usr/bin:/bin";

struct Repo {
    _base: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    scratch: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let base = tempfile::tempdir().unwrap();
        let parent = base.path().canonicalize().unwrap();
        let (root, home, scratch) = (
            parent.join("repo"),
            parent.join("home"),
            parent.join("scratch"),
        );
        for path in [&root, &home, &scratch] {
            fs::create_dir(path).unwrap();
        }
        Self {
            _base: base,
            root,
            home,
            scratch,
        }
    }

    fn init() -> Self {
        let repo = Self::new();
        repo.fixture_git(&["init", "-q", "--template=", "--initial-branch=main"]);
        repo
    }

    fn fixture_git(&self, args: &[&str]) -> String {
        let output = Command::new("/usr/bin/git")
            .current_dir(&self.root)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", PATH)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn snapshot(&self) {
        self.fixture_git(&["add", "--all"]);
        let tree = self.fixture_git(&["write-tree"]);
        let commit = self.fixture_git(&["commit-tree", tree.trim(), "-m", "fixture"]);
        self.fixture_git(&["update-ref", "HEAD", commit.trim()]);
    }

    fn policy(&self) -> Policy {
        Policy::new(&self.home, &self.scratch, vec![]).unwrap()
    }

    fn observe(
        &self,
        root: &Path,
        args: &[&str],
        limit: usize,
    ) -> Result<(String, bool), CapabilityError> {
        view::observe(root, args, limit, &self.policy(), OsStr::new(PATH))
    }

    fn diff(&self, staged: bool, path: Option<&str>) -> Result<String, CapabilityError> {
        diff(&self.root, staged, path, |root, args, limit| {
            self.observe(root, args, limit)
        })
    }

    fn status(&self) -> Result<String, CapabilityError> {
        self.observe(
            &self.root,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--ignore-submodules=dirty",
            ],
            MAX_STATUS_BYTES,
        )
        .map(|(text, _)| text)
    }
}

#[test]
fn git_diff_path_scopes_to_one_file() {
    let repo = Repo::init();
    fs::write(repo.root.join("a.txt"), "a\n").unwrap();
    fs::write(repo.root.join("b.txt"), "b\n").unwrap();
    repo.snapshot();
    fs::write(repo.root.join("a.txt"), "changed a\n").unwrap();
    fs::write(repo.root.join("b.txt"), "changed b\n").unwrap();

    let parsed: serde_json::Value =
        serde_json::from_str(&repo.diff(false, Some("a.txt")).unwrap()).unwrap();
    assert_eq!(parsed["data"]["path"], "a.txt");
    let output = parsed["data"]["output"].as_str().unwrap();
    assert!(output.contains("a.txt") && output.contains("+changed a"));
    assert!(!output.contains("b.txt"));
}

#[test]
fn git_diff_path_rejects_a_nonexistent_file() {
    let repo = Repo::init();
    assert!(matches!(
        repo.diff(false, Some("does-not-exist.txt")),
        Err(CapabilityError::NotFound { .. })
    ));
}

#[test]
fn git_diff_path_is_literal_and_refuses_paths_outside_the_project() {
    let repo = Repo::init();
    for name in ["a*.txt", "abc.txt"] {
        fs::write(repo.root.join(name), "before\n").unwrap();
    }
    repo.snapshot();
    for name in ["a*.txt", "abc.txt"] {
        fs::write(repo.root.join(name), "after\n").unwrap();
    }
    let output = repo.diff(false, Some("a*.txt")).unwrap();
    assert!(output.contains("a*.txt"));
    assert!(!output.contains("abc.txt"));
    assert!(matches!(
        repo.diff(false, Some("../home")),
        Err(CapabilityError::PathEscape { .. })
    ));
}

#[test]
fn a_bare_layout_is_not_taken_for_a_repository_even_without_confinement() {
    let repo = Repo::new();
    repo.fixture_git(&["init", "-q", "--bare", "--template="]);
    assert!(repo.status().is_err());
}

#[test]
fn a_git_file_in_the_folder_never_stands_in_for_git() {
    let repo = Repo::init();
    let planted = repo.root.join("git");
    fs::write(&planted, "#!/bin/sh\nexit 98\n").unwrap();
    fs::set_permissions(&planted, fs::Permissions::from_mode(0o755)).unwrap();
    let path = OsString::from(format!(".:{}:{PATH}", repo.root.display()));
    let (output, _) =
        view::observe(&repo.root, &["--version"], 1024, &repo.policy(), &path).unwrap();
    assert!(output.starts_with("git version"));
}

#[test]
fn yanas_git_views_show_a_changed_submodule_pointer() {
    let repo = Repo::init();
    let pointer = format!("160000,{},vendor", "1".repeat(40));
    repo.fixture_git(&["update-index", "--add", "--cacheinfo", &pointer]);
    assert!(repo.status().unwrap().contains("vendor"));
    assert!(repo.diff(true, None).unwrap().contains("Subproject commit"));
    fs::create_dir(repo.root.join("vendor")).unwrap();
    assert!(repo
        .diff(true, Some("vendor"))
        .unwrap()
        .contains("Subproject commit"));
    fs::write(
        repo.root.join(".gitmodules"),
        "[submodule \"vendor\"]\n\tpath = vendor\n\turl = ./vendor\n\tignore = all\n",
    )
    .unwrap();
    assert!(repo
        .diff(true, Some("vendor"))
        .unwrap()
        .contains("Subproject commit"));

    // The dirty exclusion keeps the commit change visible without refreshing the nested index.
    repo.fixture_git(&["-C", "vendor", "init", "-q", "--template="]);
    let tree = repo.fixture_git(&["-C", "vendor", "write-tree"]);
    let commit = repo.fixture_git(&["-C", "vendor", "commit-tree", tree.trim(), "-m", "fixture"]);
    repo.fixture_git(&["-C", "vendor", "update-ref", "HEAD", commit.trim()]);
    let marker = repo.root.join("nested-helper-ran");
    let helper = repo.root.join("nested-helper");
    fs::write(
        &helper,
        format!("#!/bin/sh\n/usr/bin/touch '{}'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        repo.root.join("vendor/.git/config"),
        format!("[core]\n\tfsmonitor = {}\n", helper.display()),
    )
    .unwrap();
    assert!(repo.status().unwrap().contains("vendor"));
    assert!(repo
        .diff(false, Some("vendor"))
        .unwrap()
        .contains(commit.trim()));
    assert!(!marker.exists());
}

#[test]
fn yanas_own_git_does_not_run_a_planted_program_outside() {
    let repo = Repo::init();
    fs::write(
        repo.root.join(".gitattributes"),
        "file filter=probe diff=probe\n",
    )
    .unwrap();
    fs::write(repo.root.join("file"), "before\n").unwrap();
    repo.snapshot();
    fs::write(repo.root.join("file"), "different after\n").unwrap();

    let inside = repo.root.join("ran");
    let outside = repo.home.join("ran");
    let canary = repo.root.join("probe.sh");
    fs::write(
        &canary,
        format!(
            "#!/bin/sh\n/usr/bin/touch '{}' '{}'\n/bin/cat\n",
            inside.display(),
            outside.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&canary, fs::Permissions::from_mode(0o755)).unwrap();
    let config = format!(
        "[core]\n\tfsmonitor = {probe}\n\thooksPath = {hooks}\n\tpager = {probe}\n\tworktree = {elsewhere}\n\tsshCommand = {probe}\n[pager]\n\tstatus = {probe}\n\tdiff = {probe}\n[status]\n\tsubmoduleSummary = true\n[diff]\n\texternal = {probe}\n[diff \"probe\"]\n\tcommand = {probe}\n\ttextconv = {probe}\n[filter \"probe\"]\n\tclean = {probe}\n\tprocess = {probe}\n\trequired = true\n[alias]\n\tstatus = !{probe}\n\tdiff = !{probe}\n[include]\n\tpath = {include}\n",
        probe = canary.display(), hooks = repo.root.join(".git/hooks").display(),
        elsewhere = repo.home.display(), include = repo.root.join("included.conf").display(),
    );
    fs::create_dir_all(repo.root.join(".git/hooks")).unwrap();
    for hook in ["post-index-change", "pre-commit", "fsmonitor-watchman"] {
        fs::copy(&canary, repo.root.join(".git/hooks").join(hook)).unwrap();
    }
    fs::write(repo.root.join(".git/config"), &config).unwrap();
    fs::write(
        repo.root.join("included.conf"),
        "intentionally invalid; observing must never load it",
    )
    .unwrap();
    let original_index = fs::read(repo.root.join(".git/index")).unwrap();

    assert!(repo.status().unwrap().contains("file"));
    assert!(repo.diff(false, None).unwrap().contains("different after"));
    assert!(repo
        .diff(false, Some("file"))
        .unwrap()
        .contains("different after"));
    assert!(!inside.exists() && !outside.exists());
    assert_eq!(
        fs::read(repo.root.join(".git/index")).unwrap(),
        original_index
    );
    assert_eq!(
        fs::read_to_string(repo.root.join(".git/config")).unwrap(),
        config
    );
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

#[test]
fn truncation_stops_at_the_last_complete_utf8_character() {
    assert_eq!(decode(vec![b'a', 0xc3], true).unwrap(), ("a".into(), true));
    assert!(decode(vec![b'a', 0xc3], false).is_err());
    assert!(decode(vec![b'a', 0xff], true).is_err());
}
