//! Ollama's own API, for what the OpenAI format has no word for: which models are installed or
//! loaded, and pulling and deleting one. Always the server on this machine, never an address
//! from outside. Chatting with it goes through `openai_compat`.

mod models;
mod pull;

pub use models::OllamaModel;
pub use pull::PullEvent;

use super::http::{Connection, Limits, Reach};
use super::stream::read_document;
use anyhow::Result;
use serde_json::json;
use std::time::Duration;

const NAME: &str = "ollama";
const BASE: &str = "http://127.0.0.1:11434";

/// These questions are answered at once or not at all.
const QUICK: Limits = Limits {
    response: Some(Duration::from_secs(10)),
    silence: Duration::from_secs(10),
    total: Some(Duration::from_secs(30)),
};

/// For a guess at startup that nobody should have to wait for.
const GLANCE: Limits = Limits {
    response: Some(Duration::from_millis(1500)),
    silence: Duration::from_millis(1500),
    total: Some(Duration::from_secs(3)),
};

pub struct Ollama {
    base: Connection,
}

impl Default for Ollama {
    fn default() -> Self {
        Self {
            base: Connection::new(BASE, Reach::Local),
        }
    }
}

impl Ollama {
    fn at(&self, path: &str) -> Connection {
        self.base.at(format!("{}{path}", self.base.url()))
    }

    /// Every model on disk.
    pub fn installed(&self) -> Result<Vec<OllamaModel>> {
        self.installed_within(QUICK)
    }

    fn installed_within(&self, limits: Limits) -> Result<Vec<OllamaModel>> {
        let response = self.at("/api/tags").with_limits(limits).get(NAME, &[])?;
        models::parse_tags(&read_document(NAME, response)?)
    }

    /// The names of the models in memory.
    pub fn running(&self) -> Result<Vec<String>> {
        let response = self.at("/api/ps").with_limits(QUICK).get(NAME, &[])?;
        models::parse_ps(&read_document(NAME, response)?)
    }

    /// The first installed model, or `None` when there is none or the server does not answer.
    /// A convenience: the caller keeps the provider's default model.
    pub fn detect_model(&self) -> Option<String> {
        let models = self.installed_within(GLANCE).ok()?;
        models.into_iter().next().map(|model| model.name)
    }

    /// Removes a model from disk. It asks nobody: that is the caller's part.
    pub fn delete(&self, name: &str) -> Result<()> {
        self.at("/api/delete")
            .with_limits(QUICK)
            .delete(NAME, &json!({ "name": name }))
    }

    /// Downloads a model and returns when it is whole. `on_event` gets the progress. It asks
    /// nobody: that is the caller's part.
    pub fn pull(&self, name: &str, on_event: impl FnMut(PullEvent)) -> Result<()> {
        // The limits of a local connection: a download may take hours, but not in silence.
        let response = self
            .at("/api/pull")
            .post(NAME, &[], &json!({ "name": name }))?;
        pull::follow(response.into_body().into_reader(), on_event)
    }
}

#[cfg(test)]
mod tests;
