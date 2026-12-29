//! Build the Git directory the observer sees. Checkout-supplied config is never loaded.

use super::super::{
    bounded_read::{open_regular, read_text},
    command::AGENT_CHILD_ENV,
    command_execution::run_prepared,
    command_isolation::{Policy, Scratch},
    program_path::{resolve_program_in, safe_path_var},
    repo::canonical_root,
    CapabilityError,
};
use super::location::{self, Location};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;

const MAX_METADATA_ENTRIES: usize = 100_000;
const MAX_STDERR: usize = 32 * 1024;

pub(in crate::capability) fn observe(
    root: &Path,
    args: &[&str],
    limit: usize,
    policy: &Policy,
    path: &OsStr,
) -> Result<(String, bool), CapabilityError> {
    let root = canonical_root(root)?;
    let program = resolve_program_in(
        ["/usr/bin/git", "/bin/git", "/run/current-system/sw/bin/git"]
            .map(std::path::PathBuf::from),
        None,
        &[],
        None,
    )
    .and_then(|program| program.into_os_string().into_string().ok())
    .ok_or_else(|| CapabilityError::Unsupported {
        detail: "Git observation needs a system Git installation".into(),
    })?;
    let private =
        Scratch::new(&policy.temporary).map_err(super::super::command_isolation::refused)?;
    let shadow = private.path();
    let location = location::find(&root, &policy.home).map_err(unprepared)?;
    populate(&location, shadow).map_err(unprepared)?;

    let mut argv = vec![program];
    argv.extend(
        [
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "status.submoduleSummary=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "protocol.allow=never",
            "-c",
            "safe.bareRepository=explicit",
        ]
        .map(String::from),
    );
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    let prepared = policy.prepare_observation(&root, argv)?;
    let mut command = prepared.command(&root)?;
    if let Some(scratch) = prepared.scratch() {
        command.env("TMPDIR", scratch);
    }
    command
        .env("HOME", shadow)
        .env(
            "PATH",
            safe_path_var(path, &location.checkout).unwrap_or_else(|| "/usr/bin:/bin".into()),
        )
        .env(AGENT_CHILD_ENV, "1")
        .env("GIT_DIR", shadow)
        .env("GIT_WORK_TREE", &location.checkout)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    prepared.check_size(&command, &root)?;
    let output = run_prepared(command, limit, MAX_STDERR)?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        let detail = if error.trim().is_empty() {
            format!("Git exited with {}", output.status)
        } else {
            error.trim().to_string()
        };
        return Err(CapabilityError::Io { detail });
    }
    super::decode(output.stdout, output.stdout_truncated)
}

fn unprepared(error: io::Error) -> CapabilityError {
    CapabilityError::Io {
        detail: format!("prepare Git observation: {error}"),
    }
}

/// Git may read these objects and refs directly. All files it could interpret as local
/// configuration live in the private directory. Reftable repos and object alternates
/// require a separate representation and are refused.
fn populate(location: &Location, shadow: &Path) -> io::Result<()> {
    let (own, git) = (&location.own, &location.common);
    expect_kind(own, true, false)?;
    expect_kind(git, true, false)?;
    forbid(&git.join("commondir"))?;
    forbid(&git.join("reftable"))?;
    expect_kind(&git.join("objects"), true, false)?;
    forbid(&git.join("objects/info/alternates"))?;
    forbid(&git.join("objects/info/http-alternates"))?;

    let mut budget = MAX_METADATA_ENTRIES;
    for directory in ["objects", "refs"] {
        let source = git.join(directory);
        expect_kind(&source, true, false)?;
        ordinary_tree(&source, &mut budget)?;
        symlink(source, shadow.join(directory))?;
    }
    // Git accepts HEAD as a file or a relative link directly naming a ref.
    expect_kind(&own.join("HEAD"), false, false)?;
    let head =
        read_text(open_regular(&own.join("HEAD")), "Git HEAD", 4096).map_err(io::Error::other)?;
    fs::write(shadow.join("HEAD"), head)?;
    link_file(own, shadow, "index", true)?;
    for name in ["packed-refs", "shallow"] {
        link_file(git, shadow, name, true)?;
    }
    fs::create_dir(shadow.join("info"))?;
    if expect_kind(&git.join("info"), true, true)? {
        for name in ["info/attributes", "info/exclude"] {
            link_file(git, shadow, name, true)?;
        }
    }
    for entry in fs::read_dir(own)? {
        spend(&mut budget)?;
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b"sharedindex.") {
            expect_kind(&entry.path(), false, false)?;
            symlink(entry.path(), shadow.join(name))?;
        }
    }
    // Compiled-in behavior, with no include directives and no executable settings.
    fs::write(
        shadow.join("config"),
        "[core]\n\trepositoryformatversion = 0\n\tbare = false\n",
    )?;
    Ok(())
}

fn forbid(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::other(format!(
            "unsupported Git metadata: {}",
            path.display()
        ))),
    }
}

fn expect_kind(path: &Path, directory: bool, optional: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => Ok(true),
        Ok(_) => Err(io::Error::other(format!(
            "unexpected Git metadata type: {}",
            path.display()
        ))),
        Err(error) if optional && error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn link_file(git: &Path, shadow: &Path, name: &str, optional: bool) -> io::Result<()> {
    let source = git.join(name);
    if expect_kind(&source, false, optional)? {
        symlink(source, shadow.join(name))?;
    }
    Ok(())
}

fn ordinary_tree(root: &Path, budget: &mut usize) -> io::Result<()> {
    let mut waiting = vec![root.to_path_buf()];
    while let Some(path) = waiting.pop() {
        for entry in fs::read_dir(&path)? {
            spend(budget)?;
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                waiting.push(entry.path());
            } else if !kind.is_file() {
                return Err(io::Error::other(format!(
                    "unexpected Git metadata type: {}",
                    entry.path().display()
                )));
            }
        }
    }
    Ok(())
}

fn spend(budget: &mut usize) -> io::Result<()> {
    *budget = budget
        .checked_sub(1)
        .ok_or_else(|| io::Error::other("too many Git metadata entries"))?;
    Ok(())
}
