//! Classify existing aliases without refusing ordinary build output.

use anyhow::{bail, Result};
use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::path::{Path, PathBuf};

pub(super) type Inode = (u64, u64);

#[derive(Debug, Default)]
pub(super) struct Aliases(HashMap<Inode, Group>);

#[derive(Debug)]
struct Group {
    links: u64,
    names: Vec<PathBuf>,
}

impl Aliases {
    pub(super) fn inspect(&mut self, root: &Metadata, entry: &Metadata, path: &Path) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if entry.dev() != root.dev() {
                bail!("project contains a filesystem mount: {}", path.display());
            }
            if let Some(inode) = shared_inode(entry) {
                let group = self.0.entry(inode).or_insert_with(|| Group {
                    links: entry.nlink(),
                    names: Vec::new(),
                });
                if group.links != entry.nlink() {
                    bail!("hard links changed while searching {}", path.display());
                }
                group.names.push(path.to_path_buf());
            }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            let _ = (root, entry, path);
            bail!("cannot verify writable inode aliases on this platform")
        }
    }

    pub(super) fn deny(
        self,
        writable: &Path,
        protected: &HashSet<Inode>,
        private: &HashSet<Inode>,
    ) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut writes = Vec::new();
        let mut reads = Vec::new();
        for (inode, group) in self.0 {
            let names = group
                .names
                .into_iter()
                .filter(|name| name.starts_with(writable));
            let names: Vec<_> = names.collect();
            if private.contains(&inode) {
                reads.extend(names.iter().cloned());
            } else if names.len() as u64 == group.links && !protected.contains(&inode) {
                continue;
            }
            writes.extend(names);
        }
        (writes, reads)
    }
}

pub(super) fn shared_inode(metadata: &Metadata) -> Option<Inode> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (metadata.is_file() && metadata.nlink() > 1).then(|| (metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}
