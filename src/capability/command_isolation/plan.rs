//! What a confined child can reach.

use super::names;
use super::{git_wiring, links};
use crate::os::platform::contract::IsolationPlan;
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

const SECRET_PLACES: &[&str] = &[
    ".ssh",
    ".aws",
    ".kube",
    ".gnupg",
    ".docker",
    ".azure",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".pgpass",
    ".git-credentials",
    ".config/gh",
    ".config/gcloud",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".yana",
    ".yana-ai",
    ".claude.json",
    ".claude/.credentials.json",
    ".codex/auth.json",
    ".vault-token",
    ".m2/settings.xml",
    ".gem/credentials",
    ".terraform.d",
    ".bash_history",
    ".zsh_history",
    "Library/Keychains",
    "Library/Cookies",
    "Library/Application Support/Google",
    "Library/Application Support/Firefox",
    ".local/state/yana-ai",
];

const WRITABLE_DEVICES: &[&str] = &["/dev/null", "/dev/zero"];

pub(super) fn project_home(root: &Path, home: &Path) -> Result<()> {
    if root.parent().is_none() || is_within(home, root)? {
        bail!("isolation needs a project folder outside the account home itself");
    }
    if names::sits_under_a_protected_name(root) {
        bail!("isolation cannot make a folder under a protected name writable");
    }
    Ok(())
}

/// On Unix compare existing ancestors by identity, including on case-insensitive mounts.
fn is_within(path: &Path, directory: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let root = std::fs::metadata(directory)?;
        for ancestor in path.ancestors() {
            match std::fs::metadata(ancestor) {
                Ok(meta) if (meta.dev(), meta.ino()) == (root.dev(), root.ino()) => {
                    return Ok(true)
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(false)
    }
    #[cfg(not(unix))]
    Ok(path.starts_with(directory))
}

#[cfg(test)]
pub(super) fn plan_for(
    root: &Path,
    home: &Path,
    temporary: &Path,
    additional_private: &[PathBuf],
) -> Result<IsolationPlan> {
    plan_for_mode(root, root, home, temporary, additional_private, true)
}

pub(super) fn private_paths(home: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    SECRET_PLACES.iter().map(|place| home.join(place))
}

pub(super) fn plan_for_mode(
    root: &Path,
    scan_root: &Path,
    home: &Path,
    temporary: &Path,
    additional_private: &[PathBuf],
    project_writes: bool,
) -> Result<IsolationPlan> {
    project_home(root, home)?;
    let mut write_allowed_paths = vec![temporary.to_path_buf()];
    for device in WRITABLE_DEVICES {
        write_allowed_paths.push(PathBuf::from(device));
        write_allowed_paths.push(Path::new(device).canonicalize()?);
    }
    let mut private: Vec<_> = private_paths(home).collect();
    private.extend_from_slice(additional_private);
    let (mut read_denied_paths, private_inodes) = links::with_targets(private)?;
    let protected = if project_writes {
        write_allowed_paths.push(root.to_path_buf());
        let protected = links::read_only_paths(scan_root)?;
        git_wiring::check(scan_root, &protected.git_directories)?;
        protected
    } else {
        links::Protected::default()
    };
    let (linked_writes, linked_reads) =
        protected
            .aliases
            .deny(root, &protected.inodes, &private_inodes);
    let mut write_denied_paths = protected.paths;
    write_denied_paths.extend(linked_writes);
    read_denied_paths.extend(linked_reads);
    read_denied_paths.sort_unstable();
    read_denied_paths.dedup();
    write_denied_paths.extend(read_denied_paths.iter().cloned());

    // Moving a folder above a protected entry would undermine a path-based denial.
    let mut write_denied_entries: Vec<_> = root.ancestors().map(Path::to_path_buf).collect();
    write_denied_entries.extend(protected.entries);
    for path in write_denied_paths
        .iter()
        .chain(&write_denied_entries.clone())
    {
        for ancestor in path.ancestors().skip(1) {
            if is_within(ancestor, root)? {
                write_denied_entries.push(ancestor.to_path_buf());
            }
        }
    }
    write_denied_entries.sort_unstable();
    write_denied_entries.dedup();
    write_denied_paths.sort_unstable();
    write_denied_paths.dedup();

    let patterns = names::patterns();
    let mut write_denied_patterns: Vec<_> = [root, temporary]
        .into_iter()
        .flat_map(|folder| {
            patterns
                .iter()
                .map(move |pattern| (folder.to_path_buf(), pattern.clone()))
        })
        .collect();
    for directory in protected.git_directories {
        if directory
            .file_name()
            .is_some_and(|name| !names::matches(name, ".git"))
        {
            write_denied_patterns.extend(
                names::linked_git_patterns()
                    .into_iter()
                    .map(|pattern| (directory.clone(), pattern)),
            );
        }
    }
    Ok(IsolationPlan {
        deny_network: true,
        write_allowed_paths,
        write_denied_paths,
        write_denied_entries,
        read_denied_paths,
        write_denied_patterns,
        deny_hard_links: true,
        deny_system_reach: true,
    })
}
