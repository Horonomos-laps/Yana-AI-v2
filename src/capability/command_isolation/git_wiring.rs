//! A project with redirectable hook or configuration paths needs a policy for
//! those paths before an approved command can write into the checkout.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

pub(super) fn check(root: &Path, directories: &[PathBuf]) -> Result<()> {
    #[cfg(unix)]
    {
        use crate::{capability::program_path::resolve_program_in, os::platform::runner::capture};
        use std::{
            collections::HashSet,
            fs,
            io::ErrorKind,
            process::Command,
            time::{Duration, Instant},
        };

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut checked = HashSet::new();
        for directory in directories {
            for name in ["config", "config.worktree"] {
                let path = directory.join(name);
                let real = match path.canonicalize() {
                    Ok(real) => real,
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        match fs::symlink_metadata(&path) {
                            Err(probe) if probe.kind() == ErrorKind::NotFound => continue,
                            _ => {
                                return Err(error)
                                    .with_context(|| format!("resolve {}", path.display()))
                            }
                        }
                    }
                    Err(error) => {
                        return Err(error).with_context(|| format!("resolve {}", path.display()))
                    }
                };
                if !real.starts_with(root) || !fs::metadata(&real)?.is_file() {
                    bail!(
                        "cannot verify Git configuration inside the project: {}",
                        path.display()
                    );
                }
                if !checked.insert(real.clone()) {
                    continue;
                }
                let program = resolve_program_in(
                    [PathBuf::from("/usr/bin/git"), PathBuf::from("/bin/git")],
                    None,
                    &[],
                    None,
                )
                .context("no system Git to inspect local hook wiring")?;
                let mut command = Command::new(program);
                command
                    .current_dir("/")
                    .env_clear()
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .args(["--no-pager", "config", "--no-includes", "--file"])
                    .arg(real)
                    .args([
                        "--name-only",
                        "--get-regexp",
                        r"^(core\.(hookspath|worktree)|include\.path|includeif\..*\.path)$",
                    ]);
                // Only ask Git for key names. Config values and diagnostic text stay out of
                // Yana's output.
                let output = capture(command, deadline, 0, 0).map_err(|error| {
                    anyhow::anyhow!("could not check Git hook wiring: {error:?}")
                })?;
                match output.status.code() {
                    Some(1) => {}
                    Some(0) => bail!(
                        "Git hook, checkout or config redirection in {}",
                        path.display()
                    ),
                    _ => bail!("cannot verify Git hook wiring in {}", path.display()),
                }
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (root, directories);
        bail!("cannot verify Git hook wiring on this platform")
    }
}
