//! Optional per-project containment for approved commands. An unreadable policy or an
//! unavailable backend refuses execution whenever containment applies.

use super::repo::canonical_root;
use super::CapabilityError;
use crate::os::platform::{
    self,
    contract::{IsolationBackend, IsolationPlan},
};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

#[cfg(all(test, target_os = "macos"))]
mod attack_tests;
mod git_wiring;
mod hard_links;
mod links;
mod names;
mod plan;
mod store;
mod store_home;
#[cfg(test)]
mod tests;

/// Whether running in this directory calls for isolation. An unknown policy returns an error.
pub fn is_enabled(root: &Path) -> Result<bool, CapabilityError> {
    let root = canonical_root(root)?;
    let policy = Policy::current().map_err(refused)?;
    Ok(!policy.coverage(&root).map_err(refused)?.is_empty())
}

/// Record a person's selection. A descendant's disabled record cannot turn off an ancestor.
pub fn set_enabled(root: &Path, enabled: bool, set_by: &str) -> Result<()> {
    if std::env::var_os(super::command::AGENT_CHILD_ENV).is_some() {
        bail!("only a person can change command isolation");
    }
    let policy = Policy::current()?;
    policy.set_enabled(root, enabled, set_by, &platform::isolation_backend())
}

pub(super) struct Policy {
    pub(super) home: PathBuf,
    pub(super) temporary: PathBuf,
    store: store::Store,
    legacy_store: Option<store::Store>,
    additional_private: Vec<PathBuf>,
}

impl Policy {
    pub(super) fn current() -> Result<Self> {
        let home = store_home::account_home()?;
        let temporary = PathBuf::from("/tmp");
        let mut private = vec![
            super::config_trust::store_dir()?,
            crate::evidence::signing::state_dir()?,
        ];
        let mut legacy_store = None;
        if let Some(alternate_home) = std::env::var_os("HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
        {
            if alternate_home != home {
                if !alternate_home.is_absolute() {
                    bail!("HOME must be absolute");
                }
                let alternate_home = alternate_home
                    .canonicalize()
                    .context("resolve alternate HOME")?;
                if alternate_home != home.canonicalize()? {
                    private.extend(plan::private_paths(&alternate_home));
                    legacy_store = Some(store::Store::new(&alternate_home)?);
                }
            }
        }
        let mut policy = Self::new(&home, &temporary, private)?;
        policy.legacy_store = legacy_store;
        Ok(policy)
    }

    pub(super) fn new(
        home: &Path,
        temporary: &Path,
        additional_private: Vec<PathBuf>,
    ) -> Result<Self> {
        let home = home.canonicalize().context("resolve account home")?;
        let store = store::Store::new(&home)?;
        if additional_private.iter().any(|path| !path.is_absolute()) {
            bail!("private store paths must be absolute");
        }
        Ok(Self {
            home,
            temporary: temporary.to_path_buf(),
            store,
            legacy_store: None,
            additional_private,
        })
    }

    fn coverage(&self, root: &Path) -> Result<Vec<PathBuf>> {
        let mut paths = self.store.coverage(root)?;
        if let Some(legacy) = &self.legacy_store {
            paths.extend(legacy.coverage(root)?);
            paths.sort_unstable_by_key(|path| std::cmp::Reverse(path.components().count()));
            paths.dedup();
        }
        Ok(paths)
    }

    fn set_enabled(
        &self,
        root: &Path,
        enabled: bool,
        set_by: &str,
        backend: &impl IsolationBackend,
    ) -> Result<()> {
        let set_by = set_by.trim();
        if set_by.is_empty() || set_by.chars().any(char::is_control) {
            bail!("who changed isolation must be a plain, non-empty name");
        }
        let root = root.canonicalize().context("resolve project")?;
        if !root.is_dir() {
            bail!("the project is not a directory");
        }
        if enabled {
            plan::project_home(&root, &self.home)?;
            require_backend(backend)?;
        }
        self.store.write(&root, enabled, set_by)
    }

    #[cfg(unix)]
    pub(super) fn prepare(
        &self,
        root: &Path,
        argv: Vec<String>,
    ) -> Result<Prepared, CapabilityError> {
        self.prepare_with(root, argv, &platform::isolation_backend(), true)
            .map_err(refused)
    }

    #[cfg(unix)]
    pub(super) fn prepare_observation(
        &self,
        root: &Path,
        argv: Vec<String>,
    ) -> Result<Prepared, CapabilityError> {
        self.prepare_with(root, argv, &platform::isolation_backend(), false)
            .map_err(refused)
    }

    #[cfg(unix)]
    fn prepare_with(
        &self,
        root: &Path,
        argv: Vec<String>,
        backend: &impl IsolationBackend,
        project_writes: bool,
    ) -> Result<Prepared> {
        let coverage = self.coverage(root)?;
        let Some(folder) = coverage.first() else {
            return Ok(Prepared {
                argv,
                scratch: None,
            });
        };
        require_backend(backend)?;
        let scratch = Scratch::new(&self.temporary)?;
        let repository = super::program_path::repository_bounds(folder, Some(&self.home))
            .context("resolve isolation project bounds")?;
        let scan_root = coverage
            .last()
            .filter(|parent| repository.starts_with(parent))
            .unwrap_or(&repository);
        let plan = plan::plan_for_mode(
            folder,
            scan_root,
            &self.home,
            scratch.path(),
            &self.additional_private,
            project_writes,
        )?;
        let argv = wrap(backend, &plan, &argv)
            .with_context(|| format!("prepare sandbox profile for {}", folder.display()))?;
        Ok(Prepared {
            argv,
            scratch: Some(scratch),
        })
    }
}

fn require_backend(backend: &impl IsolationBackend) -> Result<()> {
    let support = backend.is_available();
    if !support.is_supported() {
        bail!("the OS isolation backend cannot apply a sandbox ({support:?})");
    }
    Ok(())
}

#[cfg(unix)]
fn wrap(
    backend: &impl IsolationBackend,
    plan: &IsolationPlan,
    argv: &[String],
) -> Result<Vec<String>> {
    if argv
        .first()
        .is_none_or(|program| !Path::new(program).is_absolute())
    {
        bail!("the isolated executable must be an absolute path");
    }
    let wrapped = backend.wrap(plan, argv)?;
    if wrapped.is_empty() || wrapped == argv || !Path::new(&wrapped[0]).is_absolute() {
        bail!("the isolation backend did not return a wrapped executable");
    }
    Ok(wrapped)
}

pub(super) fn refused(error: anyhow::Error) -> CapabilityError {
    CapabilityError::SpawnFailed {
        detail: format!("command refused while preparing isolation: {error:#}"),
    }
}

#[cfg(unix)]
#[derive(Debug)]
pub(super) struct Scratch(PathBuf);

#[cfg(unix)]
impl Scratch {
    pub(super) fn new(base: &Path) -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let base = base.canonicalize().context("resolve temporary directory")?;
        let path = base.join(format!("yana-isolated-{}", uuid::Uuid::new_v4()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .with_context(|| format!("create {}", path.display()))?;
        Ok(Self(path))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(unix)]
impl Drop for Scratch {
    fn drop(&mut self) {
        // If a child made this directory unremovable, leave the yana-isolated-* entry
        // in the temporary directory for later cleanup by the account owner.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
#[derive(Debug)]
pub(super) struct Prepared {
    argv: Vec<String>,
    scratch: Option<Scratch>,
}

#[cfg(unix)]
impl Prepared {
    /// Keep this preparation alive through execution so its temporary directory stays available.
    pub(super) fn command(&self, root: &Path) -> Result<Command, CapabilityError> {
        let program = self.argv.first().ok_or(CapabilityError::EmptyCommand)?;
        let mut command = Command::new(program);
        command.args(&self.argv[1..]).current_dir(root).env_clear();
        Ok(command)
    }

    pub(super) fn scratch(&self) -> Option<&Path> {
        self.scratch.as_ref().map(Scratch::path)
    }

    pub(super) fn check_size(&self, command: &Command, root: &Path) -> Result<(), CapabilityError> {
        #[cfg(target_os = "macos")]
        if self.scratch.is_some() {
            platform::macos::isolation::exec_size::check_command(command)
                .with_context(|| format!("prepare sandbox profile for {}", root.display()))
                .map_err(refused)?;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (command, root);
        Ok(())
    }
}
