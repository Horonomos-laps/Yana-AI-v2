//! What a person must see before a search runs: where the query goes, and whether a key goes
//! with it. No network, no name lookup, no secret value.

use super::{invalid, key_variable, load_config};
use crate::capability::egress::parse_https;
use crate::capability::error::CapabilityError;
use std::path::Path;

/// A question has limited room. What it could not show whole is refused, not cut.
const MAX_SHOWN_HOST_CHARS: usize = 60;
const MAX_SHOWN_ENDPOINT_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchDisclosure {
    /// With the port when it is not the usual one: `search.example:8443`.
    pub backend_host: String,
    /// The address that will be requested, without its query and fragment.
    pub endpoint: String,
    /// NAME of the variable whose value would be sent as a key.
    pub key_variable: Option<String>,
}

impl SearchDisclosure {
    pub fn key_note(&self) -> String {
        match &self.key_variable {
            Some(name) => format!("an API key from ${name} WILL be sent"),
            None => "no API key is sent".to_string(),
        }
    }

    /// One line. The query was chosen by a model: it comes last, quoted and escaped, so it can
    /// neither push the rest out of view nor imitate it.
    pub fn summary(&self, query: &str) -> String {
        format!(
            "web search: the query goes to {}; {}; query: {query:?}",
            self.endpoint,
            self.key_note()
        )
    }
}

/// For the project's confirmed configuration. Refuses what `web_search` would refuse, except
/// what only a name lookup can tell.
pub fn disclose(root: &Path) -> Result<SearchDisclosure, CapabilityError> {
    let config = load_config(root)?;
    let mut url = parse_https(&config.endpoint)?;
    url.set_query(None);
    url.set_fragment(None);
    let host = url.host_str().unwrap_or_default();
    let backend_host = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    for (what, shown, limit) in [
        ("host", backend_host.as_str(), MAX_SHOWN_HOST_CHARS),
        ("address", url.as_str(), MAX_SHOWN_ENDPOINT_CHARS),
    ] {
        if shown.chars().count() > limit {
            return Err(invalid(format!(
                "the endpoint {what} is longer than {limit} characters"
            )));
        }
    }
    Ok(SearchDisclosure {
        backend_host,
        endpoint: url.to_string(),
        key_variable: key_variable(&config)?.map(str::to_string),
    })
}

#[cfg(test)]
mod tests;
