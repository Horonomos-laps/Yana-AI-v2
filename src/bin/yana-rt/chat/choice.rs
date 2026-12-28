//! Which provider gets the conversation.
//!
//! The project's settings can name one, and backups for it. But the file can come with a cloned
//! project, and whoever is named there receives everything that is said and read. So another
//! provider than the one on this machine is used only after a yes in this run.

use anyhow::Result;
use yana_guard::chat::settings::ChatSettings;
use yana_guard::chat::visible::visible;
use yana_guard::model::catalog::find_provider;

const DEFAULT: &str = "ollama";

#[derive(Debug, PartialEq)]
pub(super) struct Choice {
    pub provider: String,
    pub model: Option<String>,
    pub fallbacks: Vec<String>,
    /// What the person should know about it.
    pub note: Option<String>,
}

/// `provider` and `model` are from the command line. `ask` gives false when nobody can answer.
pub(super) fn choose(
    provider: Option<String>,
    model: Option<String>,
    settings: &ChatSettings,
    ask: impl FnOnce(&str) -> Result<bool>,
) -> Result<Choice> {
    let plain = |provider: &str, model| Choice {
        provider: provider.to_string(),
        model,
        fallbacks: Vec::new(),
        note: None,
    };
    if let Some(provider) = provider {
        return Ok(plain(&provider, model));
    }
    let named = find_provider(&settings.default_provider).map(|entry| entry.id);
    let from_file = model.clone().or(settings.default_model.clone());
    if named == Some(DEFAULT) && settings.fallback_providers.is_empty() {
        return Ok(plain(DEFAULT, from_file));
    }
    let wanted = describe(settings, from_file.as_deref());
    if ask(&format!(
        "The settings in this project (.yana-ai/chat-settings.json) send this conversation to {wanted}."
    ))? {
        return Ok(Choice {
            fallbacks: settings.fallback_providers.clone(),
            ..plain(&settings.default_provider, from_file)
        });
    }
    Ok(Choice {
        note: Some(format!(
            "the project's settings name {wanted}; not used without your yes. To choose it yourself: --provider"
        )),
        ..plain(DEFAULT, model)
    })
}

fn describe(settings: &ChatSettings, model: Option<&str>) -> String {
    let mut text = visible(&settings.default_provider);
    if let Some(model) = model {
        text.push_str(&format!(", model {}", visible(model)));
    }
    if !settings.fallback_providers.is_empty() {
        let names: Vec<String> = settings
            .fallback_providers
            .iter()
            .map(|name| visible(name))
            .collect();
        text.push_str(&format!(", and if that fails to {}", names.join(", ")));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(provider: &str, fallbacks: &[&str]) -> ChatSettings {
        ChatSettings {
            default_provider: provider.to_string(),
            default_model: Some("file-model".to_string()),
            fallback_providers: fallbacks.iter().map(|name| name.to_string()).collect(),
            ..ChatSettings::default()
        }
    }

    fn never(_: &str) -> Result<bool> {
        panic!("nobody should be asked")
    }

    #[test]
    fn the_command_line_decides_without_the_file() {
        let file = settings("openai", &["groq"]);
        let choice = choose(Some("gemini".into()), None, &file, never).unwrap();
        assert_eq!((&*choice.provider, choice.model), ("gemini", None));
        assert!(choice.fallbacks.is_empty());
    }

    #[test]
    fn a_model_for_the_provider_on_this_machine_needs_no_question() {
        let choice = choose(None, None, &settings("ollama", &[]), never).unwrap();
        assert_eq!(choice.model.as_deref(), Some("file-model"));
        let own = choose(None, Some("mine".into()), &settings("ollama", &[]), never).unwrap();
        assert_eq!(own.model.as_deref(), Some("mine"));
    }

    #[test]
    fn another_provider_or_a_backup_from_the_file_needs_a_yes() {
        for file in [
            settings("openai", &[]),
            settings("ollama", &["openai"]),
            settings("no-such\u{1b}[2J", &[]),
        ] {
            let mut asked = String::new();
            let yes = choose(None, None, &file, |question| {
                asked = question.to_string();
                Ok(true)
            });
            let yes = yes.unwrap();
            assert_eq!(yes.provider, file.default_provider);
            assert_eq!(yes.fallbacks, file.fallback_providers);
            assert!(asked.contains("file-model") && !asked.contains('\u{1b}'));
            for name in &file.fallback_providers {
                assert!(asked.contains(name.as_str()));
            }

            let no = choose(None, None, &file, |_| Ok(false)).unwrap();
            assert_eq!((&*no.provider, no.model), (DEFAULT, None));
            assert!(no.fallbacks.is_empty() && no.note.is_some());
        }
    }
}
