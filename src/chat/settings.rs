//! A person's preferences for chat, kept in `.yana-ai/chat-settings.json` of the project.

use super::store::Folder;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FOLDER: [&str; 1] = [".yana-ai"];
const FILE: &str = "chat-settings.json";
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ChatSettings {
    pub restore_session: bool,
    pub autosave: bool,
    pub show_metrics: bool,
    pub theme: ThemeName,
    pub default_provider: String,
    pub default_model: Option<String>,
    pub privacy: PrivacySettings,
    /// A person's own slash commands: the name without `/`, and the text it stands for, in which
    /// `{args}` is what follows the name. The text goes into the input, to be read before it is
    /// sent.
    pub custom_commands: BTreeMap<String, String>,
    /// Providers to try, in order, when the main one fails in a way another could avoid. Empty
    /// means that no other is tried.
    pub fallback_providers: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeName {
    Yana,
    YanaLight,
    Terminal,
    HighContrast,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PrivacySettings {
    pub log_messages: bool,
    pub telemetry: bool,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            restore_session: true,
            autosave: true,
            show_metrics: true,
            theme: ThemeName::Yana,
            default_provider: "ollama".to_string(),
            default_model: None,
            privacy: PrivacySettings::default(),
            custom_commands: BTreeMap::new(),
            fallback_providers: Vec::new(),
        }
    }
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            log_messages: true,
            telemetry: false,
        }
    }
}

pub fn settings_path(root: &Path) -> PathBuf {
    root.join(FOLDER[0]).join(FILE)
}

/// The defaults when there is no file. A file that cannot be used is an error, so that it is not
/// replaced by the defaults without anyone knowing.
pub fn load(root: &Path) -> Result<ChatSettings> {
    let bytes = match Folder::open(root, &FOLDER)? {
        Some(folder) => folder.read(FILE, MAX_BYTES)?,
        None => None,
    };
    let Some(bytes) = bytes else {
        return Ok(ChatSettings::default());
    };
    serde_json::from_slice(&bytes)
        .with_context(|| format!("invalid chat settings at {}", settings_path(root).display()))
}

pub fn save(root: &Path, settings: &ChatSettings) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(settings)?;
    anyhow::ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "the chat settings are larger than {MAX_BYTES} bytes"
    );
    Folder::create(root, &FOLDER)?.replace(FILE, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(settings: Option<&str>) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        if let Some(text) = settings {
            fs::create_dir(root.path().join(".yana-ai")).unwrap();
            fs::write(settings_path(root.path()), text).unwrap();
        }
        root
    }

    #[test]
    fn without_a_file_everything_stays_local_and_private() {
        let root = project(None);
        let settings = load(root.path()).unwrap();
        assert_eq!(settings, ChatSettings::default());
        assert_eq!(settings.default_provider, "ollama");
        assert!(!settings.privacy.telemetry && settings.fallback_providers.is_empty());
        assert!(!root.path().join(".yana-ai").exists());
    }

    #[test]
    fn what_a_file_does_not_say_has_its_default() {
        let root = project(Some(r#"{"theme":"high-contrast","later":1}"#));
        let expected = ChatSettings {
            theme: ThemeName::HighContrast,
            ..ChatSettings::default()
        };
        assert_eq!(load(root.path()).unwrap(), expected);
    }

    #[test]
    fn settings_come_back_as_they_were_saved() {
        let root = project(None);
        let review = ("review".to_string(), "Review {args}".to_string());
        let settings = ChatSettings {
            fallback_providers: vec!["openai".to_string(), "ollama".to_string()],
            custom_commands: BTreeMap::from([review]),
            default_model: Some("m".to_string()),
            ..ChatSettings::default()
        };
        save(root.path(), &settings).unwrap();
        save(root.path(), &settings).unwrap();
        assert_eq!(load(root.path()).unwrap(), settings);
    }

    #[test]
    fn a_file_that_cannot_be_used_is_reported_and_kept() {
        for text in ["{", r#"{"theme":"unknown"}"#] {
            let root = project(Some(text));
            let error = load(root.path()).unwrap_err().to_string();
            assert!(error.contains("invalid chat settings"), "{error}");
            assert_eq!(
                fs::read_to_string(settings_path(root.path())).unwrap(),
                text
            );
        }
        let root = project(Some(&" ".repeat(MAX_BYTES as usize + 1)));
        assert!(load(root.path()).is_err());
    }
}
