//! Reads a saved key for a request to its provider.

use super::*;
use yana_guard::model::credential_pool::Secret;

/// The key a person saved for `provider`, for a request to that provider. `None` when there is
/// none, stored keys are switched off, or an agent's command asks.
pub(crate) fn stored_key(provider: &str) -> Result<Option<Secret>> {
    if inside_agent_command() || std::env::var_os(OPT_OUT_ENV).is_some() {
        return Ok(None);
    }
    stored(provider, &NativeKeyStore)
}

fn stored(provider: &str, store: &dyn KeyStore) -> Result<Option<Secret>> {
    let Ok((_, account)) = account_for(provider) else {
        return Ok(None);
    };
    match store.get(account)? {
        Some(key) => {
            // The bytes are left out of the error: they may still be a secret.
            let Ok(text) = std::str::from_utf8(&key) else {
                bail!("the key stored for {provider} is not text; save it again");
            };
            Ok(Some(Secret::new(clean_key(text)?)))
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_store::Fake;
    use super::*;

    #[test]
    fn a_stored_key_is_found_for_its_provider_only() {
        let store = Fake::with("OPENAI_API_KEY", " key-1\n");
        let found = |provider| stored(provider, &store).unwrap();
        assert_eq!(found("openai").unwrap().expose(), "key-1");
        for provider in ["groq", "ollama", "9router", "custom"] {
            assert!(found(provider).is_none(), "{provider}");
        }
    }

    #[test]
    fn a_stored_key_that_is_not_text_is_refused_without_showing_it() {
        let store = Fake::with_bytes("OPENAI_API_KEY", b"key-\xff");
        let error = stored("openai", &store).err().unwrap().to_string();
        assert_eq!(
            error,
            "the key stored for openai is not text; save it again"
        );
    }
}
