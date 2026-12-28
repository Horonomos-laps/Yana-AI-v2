//! Every provider that speaks OpenAI's chat completions format: OpenAI itself, some twenty
//! others, the servers a person runs on this machine, and an address a person enters.

mod endpoints;
mod reply;
mod request;

use super::answer::Answer;
use super::http::{secret, Connection, Header, Reach};
use super::stream::{read_document, read_events, Flow};
use crate::model::catalog::find_provider;
use crate::model::provider::{ChatMessage, ChatProvider, ChatUsage, ModelInfo, RuntimeKind};
use crate::model::provider_error::{ProviderError, ProviderErrorKind};
use crate::model::tool::{StreamOutcome, ToolSpec};
use anyhow::{bail, Error, Result};
use serde_json::Value;

/// Longer ids, or ids with characters that do not print, are left out of a list of models.
const MAX_MODEL_ID_CHARS: usize = 200;

/// `Debug` shows no key: none is stored here.
#[derive(Debug)]
pub struct OpenAiCompatProvider {
    name: String,
    connection: Connection,
    default_model: String,
    env_var: String,
    requires_key: bool,
}

/// A provider from the catalog, by its id. `None` when it speaks another format.
pub fn builtin(id: &str) -> Option<OpenAiCompatProvider> {
    let entry = find_provider(id)?;
    let endpoint = endpoints::find(entry.id)?;
    Some(OpenAiCompatProvider {
        name: entry.id.to_string(),
        connection: Connection::new(endpoint.url, endpoint.reach()),
        default_model: endpoint.default_model.to_string(),
        env_var: entry.env_var.unwrap_or_default().to_string(),
        requires_key: entry.requires_key,
    })
}

/// The address a person entered: the full address of the chat endpoint, either on this machine
/// or HTTPS to a public host. Everything else is refused here, before a key can go there.
pub fn custom(url: &str, default_model: &str, keyless: bool) -> Result<OpenAiCompatProvider> {
    Ok(OpenAiCompatProvider {
        name: "custom".to_string(),
        connection: Connection::entered(url)?,
        default_model: default_model.to_string(),
        env_var: String::new(),
        requires_key: !keyless,
    })
}

impl OpenAiCompatProvider {
    /// A provider that needs no key is not given one: it would be a key for something else.
    fn headers(&self, api_key: Option<&str>) -> Result<Vec<Header>> {
        if !self.requires_key {
            return Ok(Vec::new());
        }
        match api_key.filter(|key| !key.trim().is_empty()) {
            Some(key) => Ok(vec![("authorization", secret(&format!("Bearer {key}"))?)]),
            None if self.env_var.is_empty() => bail!("the {} provider needs an API key", self.name),
            None => bail!(
                "{} not set. Export it, or use --provider ollama for a local model",
                self.env_var
            ),
        }
    }

    fn is_local(&self) -> bool {
        self.connection.reach() == Reach::Local
    }

    /// For a server on this machine, no answer usually means that nobody started it.
    fn explain(&self, error: Error) -> Error {
        let unreachable = error.downcast_ref::<ProviderError>().is_some_and(|error| {
            error.status.is_none() && error.kind == ProviderErrorKind::Network
        });
        if self.is_local() && unreachable {
            return error.context(format!("is the {} server running?", self.name));
        }
        error
    }

    fn models_url(&self) -> String {
        let url = self.connection.url().trim_end_matches('/');
        let base = url.strip_suffix("/chat/completions").unwrap_or(url);
        format!("{base}/models")
    }
}

impl ChatProvider for OpenAiCompatProvider {
    fn name(&self) -> &str {
        &self.name
    }
    fn default_model(&self) -> &str {
        &self.default_model
    }
    fn requires_key(&self) -> bool {
        self.requires_key
    }
    fn env_var(&self) -> &str {
        &self.env_var
    }
    fn runtime_kind(&self) -> RuntimeKind {
        if self.is_local() {
            RuntimeKind::Local
        } else {
            RuntimeKind::Remote
        }
    }
    fn supports_vision(&self) -> bool {
        matches!(
            self.name.as_str(),
            "openai" | "groq" | "openrouter" | "xai" | "glm"
        )
    }

    fn list_models(&self, api_key: Option<&str>) -> Result<Vec<ModelInfo>> {
        let response = self
            .connection
            .at(self.models_url())
            .get(&self.name, &self.headers(api_key)?)
            .map_err(|error| self.explain(error))?;
        let mut models = model_ids(&read_document(&self.name, response)?);
        if models.is_empty() {
            bail!("{} returned no models", self.name);
        }
        models.sort();
        Ok(models.into_iter().map(ModelInfo::named).collect())
    }

    fn stream_chat(
        &self,
        api_key: Option<&str>,
        model: &str,
        system: Option<&str>,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<(ChatUsage, StreamOutcome)> {
        let headers = self.headers(api_key)?;
        let body = request::build(model, system, messages, tools);
        let response = self
            .connection
            .post(&self.name, &headers, &body)
            .map_err(|error| self.explain(error))?;
        let mut reply = reply::Reply::new(Answer::new(&self.name, !tools.is_empty()));
        let end = read_events(&self.name, response.into_body().into_reader(), |event| {
            reply.take(&self.name, event, on_chunk)?;
            Ok(Flow::More)
        })?;
        reply.conclude(end)
    }
}

fn model_ids(document: &Value) -> Vec<String> {
    let listed = document.get("data").and_then(Value::as_array);
    listed
        .into_iter()
        .flatten()
        .filter_map(|model| model.get("id").and_then(Value::as_str))
        .filter(|id| !id.is_empty() && id.chars().count() <= MAX_MODEL_ID_CHARS)
        .filter(|id| crate::capability::untrusted::printable(id) == *id && !id.contains('\n'))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests;
