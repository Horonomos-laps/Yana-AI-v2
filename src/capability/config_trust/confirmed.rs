//! The one way a capability gets at repository-supplied configuration.

use super::{store_dir, trusted_bytes, ConfigKind, MissingConfig, UnreadableConfig};
use crate::capability::error::CapabilityError;
use std::path::{Path, PathBuf};

/// The bytes a person confirmed, or why there are none. `Unsupported` when the project has no
/// such file; anything else means it must not be used.
pub fn confirmed_bytes(root: &Path, kind: ConfigKind) -> Result<Vec<u8>, CapabilityError> {
    store()
        .and_then(|store| trusted_bytes(&store, root, kind))
        .map_err(|error| {
            let detail = error.to_string();
            if error.is::<MissingConfig>() {
                CapabilityError::Unsupported { detail }
            } else if error.is::<UnreadableConfig>() {
                CapabilityError::Io { detail }
            } else {
                CapabilityError::InvalidInput { detail }
            }
        })
}

#[cfg(not(test))]
fn store() -> anyhow::Result<PathBuf> {
    store_dir()
}

/// Unit tests never look at the real home folder.
#[cfg(test)]
fn store() -> anyhow::Result<PathBuf> {
    let _unused_in_tests = store_dir;
    Ok(testing::store())
}

/// Confirmations for tests in other modules: each test thread has its own store.
#[cfg(test)]
pub mod testing {
    use super::super::{allow_hash, read_config, ConfigKind};
    use std::path::{Path, PathBuf};

    thread_local! {
        static STORE: tempfile::TempDir = tempfile::tempdir().unwrap();
    }

    pub fn store() -> PathBuf {
        STORE.with(|store| store.path().join("trust"))
    }

    /// Confirms what is in the file now. An unusable file stays unconfirmed, as for a person.
    pub fn confirm(root: &Path, kind: ConfigKind) {
        if let Ok((_, hash)) = read_config(root, kind) {
            allow_hash(&store(), root, kind, &hash).unwrap();
        }
    }

    /// A project with one configuration file, not confirmed yet.
    pub fn project_with(kind: ConfigKind, text: &str) -> (tempfile::TempDir, PathBuf) {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("project");
        std::fs::create_dir_all(root.join(".yana-ai")).unwrap();
        std::fs::write(root.join(".yana-ai").join(kind.file_name()), text).unwrap();
        (outer, root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_confirmed_and_unchanged_content_is_handed_out() {
        let kind = ConfigKind::McpServers;
        let (_keep, root) = testing::project_with(kind, "{}");
        let refused = confirmed_bytes(&root, kind).unwrap_err();
        assert!(matches!(refused, CapabilityError::InvalidInput { .. }));
        assert!(refused.to_string().contains("trust allow mcp-servers"));
        testing::confirm(&root, kind);
        assert_eq!(confirmed_bytes(&root, kind).unwrap(), b"{}");
        std::fs::write(root.join(".yana-ai/mcp-servers.json"), "{ }").unwrap();
        assert!(confirmed_bytes(&root, kind).is_err());
        let missing = confirmed_bytes(&root, ConfigKind::LspServers).unwrap_err();
        assert!(matches!(missing, CapabilityError::Unsupported { .. }));
        assert!(missing.to_string().contains(".yana-ai/lsp-servers.json"));
    }
}
