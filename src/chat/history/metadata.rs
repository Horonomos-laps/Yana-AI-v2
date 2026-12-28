//! What is kept about a session besides its messages.

use super::{metadata_file, now, summary::derive_title, History, FOLDER, SCHEMA_VERSION};
use crate::chat::store::Folder;
use anyhow::{ensure, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const MAX_BYTES: u64 = 1024 * 1024;
const MAX_TITLE_CHARS: usize = 80;
const WORKSPACE: &str = "workspace.json";

/// Never holds a key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionMetadata {
    pub schema_version: String,
    pub session_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub provider: String,
    pub model: String,
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub generation: GenerationSettings,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GenerationSettings {
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub top_k: Option<u64>,
    pub max_tokens: Option<u64>,
    pub seed: Option<u64>,
    pub context_length: Option<u64>,
}

/// The sessions that are open, and the one in front.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceState {
    pub session_ids: Vec<String>,
    pub active_session_id: String,
}

impl SessionMetadata {
    pub fn new(session: &str, provider: &str, model: &str, system_prompt: Option<String>) -> Self {
        let created = now();
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            session_id: session.to_string(),
            title: derive_title(""),
            created_at: created.clone(),
            updated_at: created,
            provider: provider.to_string(),
            model: model.to_string(),
            system_prompt,
            generation: GenerationSettings::default(),
        }
    }
}

impl History {
    /// Also sets when it was updated.
    pub fn save_metadata(&self, metadata: &mut SessionMetadata) -> Result<()> {
        metadata.updated_at = now();
        self.save(&metadata_file(&metadata.session_id)?, metadata)
    }

    pub fn load_metadata(&self, session: &str) -> Result<SessionMetadata> {
        let metadata: SessionMetadata = self.read(&metadata_file(session)?)?;
        // Otherwise saving it again would write to another session.
        ensure!(
            metadata.session_id == session,
            "the details of session '{session}' belong to another one"
        );
        Ok(metadata)
    }

    pub fn rename(&self, session: &str, title: &str) -> Result<SessionMetadata> {
        let mut metadata = self.load_metadata(session)?;
        let title = title.trim();
        ensure!(!title.is_empty(), "a title cannot be empty");
        metadata.title = title.chars().take(MAX_TITLE_CHARS).collect();
        self.save_metadata(&mut metadata)?;
        Ok(metadata)
    }

    pub fn save_workspace(&self, state: &WorkspaceState) -> Result<()> {
        self.save(WORKSPACE, state)
    }

    pub fn load_workspace(&self) -> Result<WorkspaceState> {
        self.read(WORKSPACE)
    }

    fn save(&self, name: &str, value: &impl Serialize) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(value)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "{name} would be larger than {MAX_BYTES} bytes"
        );
        Folder::create(&self.root, &FOLDER)?.replace(name, &bytes)
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        let bytes = match self.folder()? {
            Some(folder) => folder.read(name, MAX_BYTES)?,
            None => None,
        };
        let bytes = bytes.with_context(|| format!("there is no {name} in this project"))?;
        serde_json::from_slice(&bytes).with_context(|| format!("{name} is damaged"))
    }
}
