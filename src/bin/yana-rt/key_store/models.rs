//! Fetch a provider's model list with its stored key and return the provider's JSON.

use std::time::Duration;

use anyhow::{bail, Result};

use super::{
    account_for, clean_key, inside_agent_command, refuse_agent, refuse_extra, KeyStore,
    NativeKeyStore, OPT_OUT_ENV,
};

const MAX_LIST_BYTES: u64 = 4_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Auth {
    Bearer,
    Anthropic,
    Google,
}

const ENDPOINTS: &[(&str, &str, Auth)] = &[
    (
        "anthropic",
        "https://api.anthropic.com/v1/models?limit=1000",
        Auth::Anthropic,
    ),
    ("openai", "https://api.openai.com/v1/models", Auth::Bearer),
    (
        "gemini",
        "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000",
        Auth::Google,
    ),
    (
        "groq",
        "https://api.groq.com/openai/v1/models",
        Auth::Bearer,
    ),
    ("deepseek", "https://api.deepseek.com/models", Auth::Bearer),
    (
        "openrouter",
        "https://openrouter.ai/api/v1/models",
        Auth::Bearer,
    ),
    ("xai", "https://api.x.ai/v1/language-models", Auth::Bearer),
    (
        "novita",
        "https://api.novita.ai/openai/v1/models",
        Auth::Bearer,
    ),
    (
        "nvidia",
        "https://integrate.api.nvidia.com/v1/models",
        Auth::Bearer,
    ),
    ("minimax", "https://api.minimax.io/v1/models", Auth::Bearer),
    (
        "glm",
        "https://open.bigmodel.cn/api/paas/v4/models",
        Auth::Bearer,
    ),
    (
        "huggingface",
        "https://router.huggingface.co/v1/models",
        Auth::Bearer,
    ),
    ("kimi", "https://api.moonshot.ai/v1/models", Auth::Bearer),
];

fn endpoint(provider: &str) -> Option<(&'static str, Auth)> {
    ENDPOINTS
        .iter()
        .find(|(name, _, _)| *name == provider)
        .map(|(_, url, auth)| (*url, *auth))
}

fn build_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(90)))
        .timeout_recv_body(Some(Duration::from_secs(300)))
        .http_status_as_error(false)
        // Return the redirect status without forwarding the key headers.
        .max_redirects(0)
        .max_redirects_will_error(false);
    #[cfg(test)]
    // Loopback fixtures must stay local even when a proxy is configured.
    let config = config.proxy(None);

    ureq::Agent::new_with_config(config.build())
}

fn fetch(url: &str, auth: Auth, key: &str) -> Result<String> {
    let agent = build_agent();
    let request = agent.get(url).header("accept", "application/json");
    let request = match auth {
        Auth::Bearer => request.header("authorization", format!("Bearer {key}")),
        Auth::Anthropic => request
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01"),
        Auth::Google => request.header("x-goog-api-key", key),
    };
    // Keep transport errors and failed response bodies out of command output.
    let Ok(mut response) = request.call() else {
        bail!("the provider could not be reached");
    };
    if !response.status().is_success() {
        bail!("{}", refusal(response.status().as_u16()));
    }
    let Ok(body) = response
        .body_mut()
        .with_config()
        .limit(MAX_LIST_BYTES)
        .read_to_string()
    else {
        bail!("the model list could not be read, or is larger than {MAX_LIST_BYTES} bytes");
    };
    if body.contains(key) {
        bail!("the provider's answer repeats the key, so it is not printed");
    }
    Ok(body)
}

fn refusal(status: u16) -> String {
    let reason = match status {
        401 => "the provider rejected this key; check it or save a new one",
        403 => "this key is not allowed to list models",
        429 => "the provider's rate limit was reached; try again shortly",
        500..=599 => "the provider has a server problem; try again later",
        _ => return format!("HTTP {status}"),
    };
    format!("{reason} (HTTP {status})")
}

fn list(
    provider: &str,
    from_agent: bool,
    store: &dyn KeyStore,
    fetch_list: impl FnOnce(&str, Auth, &str) -> Result<String>,
) -> Result<String> {
    refuse_agent(from_agent)?;
    let (provider, account) = account_for(provider)?;
    let Some((url, auth)) = endpoint(provider) else {
        bail!("provider '{provider}' has no model list here; type the model ID");
    };
    let Some(key) = store.get(account)? else {
        bail!("no key is stored for '{provider}'");
    };
    let Ok(key) = std::str::from_utf8(&key) else {
        bail!("the stored key for {account} is not text");
    };
    fetch_list(url, auth, clean_key(key)?)
}

pub(crate) fn cmd_models(provider: &str, extra: &[String]) -> Result<()> {
    refuse_extra(extra)?;
    if std::env::var_os(OPT_OUT_ENV).is_some() {
        bail!("{OPT_OUT_ENV} is set, so stored keys are not used");
    }
    println!(
        "{}",
        list(provider, inside_agent_command(), &NativeKeyStore, fetch)?
    );
    Ok(())
}

#[cfg(test)]
#[path = "models/tests.rs"]
mod tests;
