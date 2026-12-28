//! Chat. The connections to model providers are here: one `ChatProvider` per kind of API.
//!
//! What they share is here once. `http` decides where a request may go and how long it may
//! take, `stream` reads a streamed answer within limits, and `answer` decides whether what
//! arrived is complete. An adapter only knows its provider's format.

pub mod anthropic;
pub mod approval_preview;
pub mod environment;
pub mod executor;
pub mod gemini;
pub mod gen_options;
pub mod history;
pub mod input;
pub mod ollama_native;
pub mod openai_compat;
pub mod session;
pub mod settings;
pub mod tools;
pub mod visible;

mod answer;
mod failure;
mod http;
mod store;
mod stream;

use crate::model::catalog::find_provider;
use crate::model::provider::ChatProvider;
use std::sync::Arc;

/// The connection for a provider's id or alias, in the form `model::wiring` asks for. An address
/// a person enters goes through `openai_compat::custom` instead.
pub fn select_provider(name: &str) -> Result<Arc<dyn ChatProvider>, String> {
    // The name is not repeated: people do paste keys into the wrong place.
    let entry = find_provider(name).ok_or("unknown provider")?;
    match entry.id {
        "anthropic" => Ok(Arc::new(anthropic::AnthropicProvider::default())),
        "gemini" => Ok(Arc::new(gemini::GeminiProvider::default())),
        id => match openai_compat::builtin(id) {
            Some(provider) => Ok(Arc::new(provider)),
            None => Err(format!("no connection for the provider {id}")),
        },
    }
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
