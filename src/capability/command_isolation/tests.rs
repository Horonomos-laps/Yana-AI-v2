use super::*;
use crate::os::platform::capabilities::Support;
use std::{ffi::OsStr, fs};

#[cfg(target_os = "macos")]
pub(super) mod live;

pub(super) struct Fixture {
    _base: tempfile::TempDir,
    pub(super) root: PathBuf,
    pub(super) home: PathBuf,
    #[cfg(target_os = "macos")]
    pub(super) outside: PathBuf,
    pub(super) temporary: PathBuf,
}

pub(super) fn fixture() -> Fixture {
    let base = tempfile::tempdir().unwrap();
    let at = |name: &str| {
        let path = base.path().canonicalize().unwrap().join(name);
        fs::create_dir(&path).unwrap();
        path
    };
    Fixture {
        root: at("project"),
        home: at("home"),
        #[cfg(target_os = "macos")]
        outside: at("outside"),
        temporary: at("tmp"),
        _base: base,
    }
}

impl Fixture {
    pub(super) fn policy(&self) -> Policy {
        Policy::new(&self.home, &self.temporary, Vec::new()).unwrap()
    }

    #[cfg(unix)]
    pub(super) fn execute(
        &self,
        root: &Path,
        args: &[&str],
    ) -> Result<crate::capability::CommandOutcome, CapabilityError> {
        crate::capability::command_execution::run(
            root,
            &args.iter().map(|arg| (*arg).into()).collect::<Vec<_>>(),
            &self.policy(),
            OsStr::new("/usr/bin:/bin"),
        )
    }
}

#[test]
fn nothing_chosen_means_off() {
    let fx = fixture();
    assert_eq!(fx.policy().store.covering(&fx.root).unwrap(), None);
}

#[test]
fn who_changed_it_must_be_a_plain_name() {
    let fx = fixture();
    for bad in ["", "  ", "a\nb", "a\0b"] {
        assert!(
            fx.policy()
                .set_enabled(&fx.root, false, bad, &Unavailable)
                .is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn a_folder_under_a_protected_name_cannot_be_confined() {
    for folder in [
        "/w/.claude/worktrees/p",
        "/w/.GIT/p",
        "/w/.vscode",
        "/w/.huſKy",
        "/w/core/gateſ/pkg",
    ] {
        assert!(
            names::sits_under_a_protected_name(Path::new(folder)),
            "{folder}"
        );
    }
    assert!(!names::sits_under_a_protected_name(Path::new(
        "/w/claude/git/p"
    )));
}

#[test]
fn the_home_folder_cannot_be_turned_on() {
    let fx = fixture();
    assert!(plan::project_home(&fx.home, &fx.home).is_err());
    assert!(plan::project_home(Path::new("/"), &fx.home).is_err());
}

#[test]
fn a_folder_too_large_to_search_refuses_the_command() {
    let fx = fixture();
    for number in 0..8 {
        fs::write(fx.root.join(format!("file{number}")), "x").unwrap();
    }
    assert!(links::protected_entries(&fx.root, 100).is_ok());
    let refused = links::protected_entries(&fx.root, 3)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("too large"), "{refused}");
}

struct Unavailable;

impl IsolationBackend for Unavailable {
    fn is_available(&self) -> Support {
        Support::Unsupported
    }
    fn wrap(&self, _: &IsolationPlan, _: &[String]) -> Result<Vec<String>> {
        panic!("an unavailable backend must not wrap or launch the original program")
    }
}

#[cfg(unix)]
#[test]
fn a_required_but_unavailable_sandbox_never_prepares_original_argv() {
    let fx = fixture();
    let policy = fx.policy();
    policy.store.write(&fx.root, true, "test").unwrap();
    let error = policy
        .prepare_with(&fx.root, vec!["/bin/echo".into()], &Unavailable, true)
        .unwrap_err();
    assert!(error.to_string().contains("cannot apply a sandbox"));
    assert_eq!(fs::read_dir(&fx.temporary).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn an_unknown_policy_never_starts_a_command() {
    let fx = fixture();
    fs::create_dir(fx.home.join(".yana-ai")).unwrap();
    fs::write(fx.home.join(".yana-ai/isolation"), b"not a directory").unwrap();
    let output = fx.execute(&fx.root, &["touch", "unexpected"]);
    assert!(matches!(output, Err(CapabilityError::SpawnFailed { .. })));
    assert!(!fx.root.join("unexpected").exists());
}

#[cfg(unix)]
#[test]
fn a_protected_gitfile_and_its_common_directory_are_kept_read_only() {
    let fx = fixture();
    let metadata = fx.root.join("metadata");
    let common = fx.root.join("shared");
    fs::create_dir(&metadata).unwrap();
    fs::create_dir(&common).unwrap();
    fs::write(fx.root.join(".git"), "gitdir: metadata\n").unwrap();
    // A metadata pointer to a sibling, as used by linked working trees.
    fs::write(metadata.join("commondir"), "../shared\n").unwrap();
    let protected = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap();
    assert!(protected.write_denied_paths.contains(&metadata));
    assert!(protected.write_denied_paths.contains(&common));
    assert!(protected.deny_hard_links);
}

#[cfg(unix)]
#[test]
fn protected_links_are_followed_in_generated_dirs_and_across_multiple_hops() {
    use std::os::unix::fs::symlink;
    let fx = fixture();
    let generated = fx.root.join("node_modules/pkg");
    let shared = fx.root.join("shared");
    fs::create_dir_all(&generated).unwrap();
    fs::create_dir(&shared).unwrap();
    symlink("../../first", generated.join(".huſKy")).unwrap();
    symlink("second", fx.root.join("first")).unwrap();
    symlink("shared", fx.root.join("second")).unwrap();
    let protected = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap();
    for path in [
        generated.join(".huſKy"),
        fx.root.join("first"),
        fx.root.join("second"),
        shared,
    ] {
        assert!(
            protected.write_denied_paths.contains(&path),
            "{}",
            path.display()
        );
    }
}

#[cfg(unix)]
#[test]
fn existing_external_hard_links_are_denied_without_refusing_the_project() {
    let fx = fixture();
    let file = fx.home.join("outside");
    fs::write(&file, "stand-in").unwrap();
    let nested = fx.root.join("nested");
    fs::create_dir(&nested).unwrap();
    let alias = nested.join("alias");
    fs::hard_link(&file, &alias).unwrap();
    let plan = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap();
    assert!(plan.write_allowed_paths.contains(&fx.root));
    assert!(plan.write_denied_paths.contains(&alias));
    assert!(plan.write_denied_entries.contains(&nested));
    assert!(plan.deny_hard_links);
}

#[cfg(unix)]
#[test]
fn all_names_of_an_ordinary_inode_can_be_writable() {
    let fx = fixture();
    let file = fx.root.join("original");
    let alias = fx.root.join("alias");
    fs::write(&file, "stand-in").unwrap();
    fs::hard_link(&file, &alias).unwrap();
    let plan = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap();
    assert!(!plan.write_denied_paths.contains(&file));
    assert!(!plan.write_denied_paths.contains(&alias));
}

#[cfg(unix)]
#[test]
fn redirects_of_git_hooks_or_configuration_require_a_separate_write_policy() {
    let fx = fixture();
    let metadata = fx.root.join(".git");
    fs::create_dir(&metadata).unwrap();
    for text in [
        "[core]\n\thooksPath = project-hooks\n",
        "[include]\n\tpath = local-settings\n",
        "[includeIf \"gitdir:./\"]\n\tpath = local-settings\n",
    ] {
        fs::write(metadata.join("config"), text).unwrap();
        let error = plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).unwrap_err();
        assert!(error.to_string().contains("redirection"), "{error:#}");
    }
    fs::write(metadata.join("config"), "[core]\n\tbare = false\n").unwrap();
    assert!(plan::plan_for(&fx.root, &fx.home, &fx.temporary, &[]).is_ok());
}

#[cfg(unix)]
#[test]
fn narrower_isolation_keeps_aliases_from_the_enclosing_project_protected() {
    use std::os::unix::fs::symlink;

    let fx = fixture();
    let child = fx.root.join("child");
    let alias_target = child.join("settings");
    fs::create_dir_all(&alias_target).unwrap();
    symlink("child/settings", fx.root.join(".claude")).unwrap();
    let policy = fx.policy();
    policy.store.write(&fx.root, true, "test").unwrap();
    policy.store.write(&child, true, "test").unwrap();
    let coverage = policy.coverage(&child).unwrap();
    assert_eq!(coverage, [child.clone(), fx.root.clone()]);

    let plan = plan::plan_for_mode(
        &coverage[0],
        &coverage[1],
        &fx.home,
        &fx.temporary,
        &[],
        true,
    )
    .unwrap();
    assert!(plan.write_allowed_paths.contains(&child));
    assert!(!plan.write_allowed_paths.contains(&fx.root));
    assert!(plan.write_denied_paths.contains(&alias_target));
}
