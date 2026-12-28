//! `web.search`: one query to the search service the user chose.
//!
//! The service is named in `.yana-ai/web-search.json`: a SearXNG-style address that answers
//! `GET <endpoint>?q=..&format=json` with `{"results":[{"title","url","content"}]}`. A model can
//! neither set nor change it, and it is not used before a person has confirmed that file. The
//! query leaves this machine, so the caller must have approval for each call. Results are data
//! from outside: shortened, screened and labelled.
//!
//! An API key is read from the environment variable the file NAMES. Its value is never stored,
//! logged or put in an error.

mod disclosure;
mod results;

pub use disclosure::{disclose, SearchDisclosure};

use super::config_trust::{confirmed_bytes, ConfigKind};
use super::egress::{
    get_checked, parse_https, system_resolver, Resolver, Transport, UreqTransport,
};
use super::envelope::encode;
use super::error::CapabilityError;
use super::untrusted::{guard, is_invisible_format_char};
use serde::Deserialize;
use std::path::Path;

const CONFIG_PATH: &str = ".yana-ai/web-search.json";
const MAX_CONFIG_BYTES: usize = 16 * 1024;
const MAX_QUERY_CHARS: usize = 300;
const MAX_BODY_BYTES: usize = 256 * 1024;
const DEFAULT_RESULTS: usize = 5;
const MAX_RESULTS: usize = 10;
const MAX_KEY_VARIABLE_CHARS: usize = 40;
/// The file comes with the project. Without this prefix a cloned project could name any secret
/// in the environment and have it sent to a host of its choosing.
const KEY_PREFIX: &str = "YANA_SEARCH_";

#[derive(Debug, Clone, Deserialize)]
pub struct SearchConfig {
    pub endpoint: String,
    /// NAME of the environment variable that holds the key, if the service needs one.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub max_results: Option<usize>,
}

/// What a search touches outside this program, so that tests can replace all of it.
pub struct Outside<'a> {
    pub transport: &'a dyn Transport,
    pub resolve: Resolver<'a>,
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

fn invalid(detail: impl Into<String>) -> CapabilityError {
    CapabilityError::InvalidInput {
        detail: detail.into(),
    }
}

/// Whether the project has a search configuration at all, usable or not.
pub fn is_configured(root: &Path) -> bool {
    root.join(CONFIG_PATH).is_file()
}

fn load_config(root: &Path) -> Result<SearchConfig, CapabilityError> {
    let bytes = confirmed_bytes(root, ConfigKind::WebSearch)?;
    if bytes.len() > MAX_CONFIG_BYTES {
        return Err(invalid(format!(
            "{CONFIG_PATH} is larger than {MAX_CONFIG_BYTES} bytes"
        )));
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| invalid(format!("{CONFIG_PATH} is not valid: {error}")))
}

fn key_variable(config: &SearchConfig) -> Result<Option<&str>, CapabilityError> {
    let Some(name) = config.api_key_env.as_deref() else {
        return Ok(None);
    };
    let plain = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    if name.len() > MAX_KEY_VARIABLE_CHARS
        || !name.starts_with(KEY_PREFIX)
        || !name.chars().all(plain)
    {
        return Err(invalid(format!(
            "api_key_env must be an upper-case variable name starting with {KEY_PREFIX}, at most {MAX_KEY_VARIABLE_CHARS} characters"
        )));
    }
    Ok(Some(name))
}

/// The query as it will be sent, or why it cannot be. To be called before a person is asked, so
/// that no query that could imitate other lines of the question gets on their screen.
pub fn validate_query(query: &str) -> Result<String, CapabilityError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(invalid("query must not be empty"));
    }
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(invalid(format!(
            "query is longer than {MAX_QUERY_CHARS} characters"
        )));
    }
    if query
        .chars()
        .any(|c| c.is_control() || is_invisible_format_char(c))
    {
        return Err(invalid(
            "query must not contain control or invisible formatting characters",
        ));
    }
    Ok(query.to_string())
}

/// Searches with the project's confirmed configuration. Must only be reached after approval.
pub fn web_search(root: &Path, query: &str) -> Result<String, CapabilityError> {
    let outside = Outside {
        transport: &UreqTransport,
        resolve: &system_resolver,
        env: &|name| std::env::var(name).ok(),
    };
    search_with(&load_config(root)?, &outside, query)
}

pub fn search_with(
    config: &SearchConfig,
    outside: &Outside<'_>,
    query: &str,
) -> Result<String, CapabilityError> {
    let query = validate_query(query)?;
    let mut url = parse_https(&config.endpoint)?;
    url.query_pairs_mut()
        .append_pair("q", &query)
        .append_pair("format", "json");
    let mut headers = Vec::new();
    if let Some(name) = key_variable(config)? {
        let key = (outside.env)(name).ok_or_else(|| {
            invalid(format!(
                "the environment variable {name} named in {CONFIG_PATH} is not set"
            ))
        })?;
        headers.push(("Authorization".to_string(), format!("Bearer {key}")));
    }
    let reply = get_checked(
        outside.transport,
        outside.resolve,
        url.as_str(),
        &headers,
        MAX_BODY_BYTES,
    )?;
    if !(200..300).contains(&reply.status) {
        return Err(CapabilityError::External {
            detail: format!("the search backend answered HTTP {}", reply.status),
        });
    }
    let limit = config.max_results.unwrap_or(DEFAULT_RESULTS);
    let listing = results::render(&reply.body, limit.clamp(1, MAX_RESULTS))?;
    let content = guard("web.search", &listing)?;
    // Where the query went is part of the answer.
    let backend = url.host_str().unwrap_or("?");
    encode(
        "web.search",
        serde_json::json!({"query": query, "backend": backend, "content": content}),
        false,
    )
}

#[cfg(test)]
mod result_tests;
#[cfg(test)]
mod tests;
