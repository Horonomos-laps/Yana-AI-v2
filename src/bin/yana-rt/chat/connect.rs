//! From a choice to a connection, with its key. The key comes from the environment, or from the
//! Keychain if the person saved it there, and never from the command line or the project.

use super::choice::Choice;
use crate::key_store::stored_key;
use anyhow::{anyhow, bail, Context, Result};
use std::sync::Arc;
use yana_guard::chat::{ollama_native::Ollama, openai_compat, select_provider};
use yana_guard::model::credential_pool::{Secret, SystemClock};
use yana_guard::model::provider::ChatProvider;
use yana_guard::model::wiring::{assemble, resolve_primary_key};

pub(super) struct Route {
    pub provider: Arc<dyn ChatProvider>,
    pub model: String,
    pub api_key: Option<Secret>,
    pub notes: Vec<String>,
}

pub(super) fn connect(choice: &Choice, url: Option<&str>) -> Result<Route> {
    let model = choice.model.as_deref();
    let provider: Arc<dyn ChatProvider> = match (choice.provider.as_str(), url) {
        ("custom", Some(url)) => {
            let model = model.context("an address needs --model")?;
            Arc::new(openai_compat::custom(url, model, true)?)
        }
        ("custom", None) => bail!("the provider 'custom' needs --url"),
        (_, Some(_)) => bail!("--url goes with no other provider than 'custom'"),
        // The error does not repeat the name: people do paste keys into the wrong place.
        (name, None) => select_provider(name).map_err(|error| anyhow!(error))?,
    };
    let model = match model {
        Some(model) => model.to_string(),
        None => installed(&*provider).unwrap_or_else(|| provider.default_model().to_string()),
    };
    let api_key = key(&*provider)?;
    let wiring = assemble(
        provider,
        &choice.fallbacks,
        &select_provider,
        &environment,
        Arc::new(SystemClock),
        std::thread::sleep,
    );
    Ok(Route {
        provider: wiring.provider,
        model,
        api_key,
        notes: wiring.notes,
    })
}

/// Ollama's default model is of no use when it was never pulled.
fn installed(provider: &dyn ChatProvider) -> Option<String> {
    (provider.name() == "ollama")
        .then(|| Ollama::default().detect_model())
        .flatten()
}

fn key(provider: &dyn ChatProvider) -> Result<Option<Secret>> {
    if !provider.requires_key() {
        return Ok(None);
    }
    let (name, variable) = (provider.name(), provider.env_var());
    if let Some(key) = resolve_primary_key(variable, &environment) {
        return Ok(Some(key));
    }
    match stored_key(name)? {
        Some(key) => Ok(Some(key)),
        None => bail!("there is no key for {name}: set {variable}, or save one with `yana-rt os credential set {name}`"),
    }
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok()
}
