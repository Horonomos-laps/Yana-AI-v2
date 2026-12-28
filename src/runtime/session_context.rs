use std::path::PathBuf;

/// Session identity and workspace. The model and provider for an individual
/// request are selected by the turn, and credentials are never session metadata.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SessionContext {
    pub session_id: String,
    pub repo_root: PathBuf,
}

impl SessionContext {
    pub fn new(session_id: impl Into<String>, repo_root: PathBuf) -> Self {
        Self {
            session_id: session_id.into(),
            repo_root,
        }
    }
}
