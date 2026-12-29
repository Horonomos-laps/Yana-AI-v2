use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use yana_guard::model::credential_pool::Secret;
use yana_guard::provider_catalog::find_provider;

use crate::inside_agent_command;
use crate::removal_record::{self, RemovalRecord};

#[path = "key_store/models.rs"]
pub(crate) mod models;

const OPT_OUT_ENV: &str = "YANA_NO_KEY_STORE";
const ALREADY_STORED_EXIT: u8 = 3;
const MAX_KEY_BYTES: usize = 8 * 1024;
const PLAIN_HTTP_PROVIDERS: &[&str] = &["9router"];

trait KeyStore {
    fn check_write_support(&self) -> Result<()> {
        Ok(())
    }
    fn get(&self, account: &str) -> Result<Option<Vec<u8>>>;
    fn set(&self, account: &str, value: &[u8]) -> Result<()>;
    /// Returns false if an item already exists.
    fn add(&self, account: &str, value: &str) -> Result<bool>;
    /// Removing an absent item succeeds.
    fn remove(&self, account: &str) -> Result<()>;
}

struct NativeKeyStore;

#[cfg(target_os = "macos")]
const SERVICE: &str = "yana-ai";
#[cfg(target_os = "macos")]
const ITEM_NOT_FOUND: i32 = -25300;
#[cfg(target_os = "macos")]
const DUPLICATE_ITEM: i32 = -25299;
#[cfg(target_os = "macos")]
const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

#[cfg(target_os = "macos")]
impl KeyStore for NativeKeyStore {
    fn get(&self, account: &str) -> Result<Option<Vec<u8>>> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let wanted = account.to_owned();
        // The Keychain can block while its permission dialog is open.
        std::thread::spawn(move || {
            let _ = sender.send(security_framework::passwords::get_generic_password(
                SERVICE, &wanted,
            ));
        });
        let Ok(read) = receiver.recv_timeout(READ_TIMEOUT) else {
            bail!("the Keychain did not answer for {account}; allow access in the macOS dialog and try again");
        };
        match read {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => bail!(
                "the Keychain refused to read {account} (status {})",
                error.code()
            ),
        }
    }

    fn set(&self, account: &str, value: &[u8]) -> Result<()> {
        security_framework::passwords::set_generic_password(SERVICE, account, value).map_err(
            |error| {
                anyhow::anyhow!(
                    "the Keychain refused to save {account} (status {})",
                    error.code()
                )
            },
        )
    }

    fn add(&self, account: &str, value: &str) -> Result<bool> {
        let keychain =
            security_framework::os::macos::keychain::SecKeychain::default().map_err(|error| {
                anyhow::anyhow!("the Keychain could not be opened (status {})", error.code())
            })?;
        match keychain.add_generic_password(SERVICE, account, value.as_bytes()) {
            Ok(()) => Ok(true),
            Err(error) if error.code() == DUPLICATE_ITEM => Ok(false),
            Err(error) => bail!(
                "the Keychain refused to save {account} (status {})",
                error.code()
            ),
        }
    }

    fn remove(&self, account: &str) -> Result<()> {
        match security_framework::passwords::delete_generic_password(SERVICE, account) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => bail!(
                "the Keychain refused to remove {account} (status {})",
                error.code()
            ),
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl KeyStore for NativeKeyStore {
    fn check_write_support(&self) -> Result<()> {
        bail!("storing keys is only available on macOS; elsewhere the app sends the key with each request")
    }

    fn get(&self, _account: &str) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }

    fn set(&self, _account: &str, _value: &[u8]) -> Result<()> {
        self.check_write_support()
    }

    fn add(&self, _account: &str, _value: &str) -> Result<bool> {
        self.check_write_support().map(|()| false)
    }

    fn remove(&self, _account: &str) -> Result<()> {
        bail!("storing keys is only available on macOS")
    }
}

fn account_for(provider: &str) -> Result<(&'static str, &'static str)> {
    let Some(selected) = find_provider(provider) else {
        // The input could be a key typed in place of a provider ID.
        bail!("unknown provider; `yana-rt os credential status` lists the provider IDs");
    };
    if PLAIN_HTTP_PROVIDERS.contains(&selected.id) {
        bail!(
            "provider '{}' is reached over plain http, so its key is not stored",
            selected.id
        );
    }
    match selected.env_var {
        Some(account) if selected.requires_key && !account.is_empty() => Ok((selected.id, account)),
        _ => bail!("provider '{}' takes no key", selected.id),
    }
}

fn read_key(input: &mut dyn Read) -> Result<String> {
    let mut bytes = Vec::new();
    input
        .take(MAX_KEY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_KEY_BYTES {
        bail!("the key is longer than {MAX_KEY_BYTES} bytes");
    }
    let Ok(text) = String::from_utf8(bytes) else {
        bail!("the key is not text");
    };
    clean_key(&text).map(str::to_owned)
}

fn clean_key(text: &str) -> Result<&str> {
    let key = text.trim();
    if key.is_empty() {
        bail!("no key was given");
    }
    if !key.chars().all(|c| c.is_ascii_graphic()) {
        bail!("a key can only hold printable ASCII characters, with no spaces or line breaks");
    }
    Ok(key)
}

fn set(
    provider: &str,
    if_absent: bool,
    from_agent: bool,
    input: &mut dyn Read,
    store: &dyn KeyStore,
    record: impl FnOnce() -> Option<PathBuf>,
) -> Result<u8> {
    refuse_agent(from_agent)?;
    let (provider, account) = account_for(provider)?;
    store.check_write_support()?;
    let key = read_key(input)?;
    let mut record = RemovalRecord::open(record())?;
    if if_absent {
        if !store.add(account, &key)? {
            return Ok(ALREADY_STORED_EXIT);
        }
    } else {
        replace_key(store, provider, account, key.as_bytes())?;
    }
    record
        .note(account, false)
        .context("the key was saved, but the removal record was not updated")?;
    Ok(0)
}

fn replace_key(store: &dyn KeyStore, provider: &str, account: &str, key: &[u8]) -> Result<()> {
    let previous = store.get(account).with_context(|| format!(
        "could not read the existing key. Nothing was changed. Run `yana-rt os credential remove {provider}` then `yana-rt os credential set {provider}`",
    ))?;
    // Recreate the item so an older item's access list is discarded.
    store.remove(account)?;
    let Err(error) = store.set(account, key) else {
        return Ok(());
    };
    let Some(previous) = previous else {
        return Err(error).context("could not save the key");
    };
    match store.set(account, &previous) {
        Ok(()) => Err(error).context("could not save the new key. The previous key was restored"),
        Err(restore) => Err(error).context(format!(
            "could not save the new key or restore the previous key. The key is gone and must be entered again. Restore failed: {restore:#}"
        )),
    }
}

fn remove(
    provider: &str,
    from_agent: bool,
    store: &dyn KeyStore,
    record: impl FnOnce() -> Option<PathBuf>,
) -> Result<()> {
    refuse_agent(from_agent)?;
    let (_, account) = account_for(provider)?;
    store.check_write_support()?;
    let mut record = RemovalRecord::open(record())?;
    let changed = record.note(account, true)?;
    let Err(error) = store.remove(account) else {
        return Ok(());
    };
    if !changed {
        return Err(error);
    }
    match record.restore() {
        Ok(()) => Err(error).context("could not remove the key. The removal record was restored"),
        Err(restore) => Err(error).context(format!(
            "could not remove the key and could not restore the removal record: {restore:#}"
        )),
    }
}

fn refuse_agent(from_agent: bool) -> Result<()> {
    if from_agent {
        bail!("this was started by an agent's command; a person manages keys in a Yana app or their own terminal");
    }
    Ok(())
}

fn refuse_extra(extra: &[String]) -> Result<()> {
    if !extra.is_empty() {
        bail!("only the provider ID goes on the command line; a key is read from a pipe");
    }
    Ok(())
}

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
        Some(key) => Ok(Some(Secret::new(clean_key(&key)?))),
        None => Ok(None),
    }
}

pub(crate) fn cmd_set(provider: &str, if_absent: bool, extra: &[String]) -> Result<ExitCode> {
    refuse_extra(extra)?;
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        NativeKeyStore.check_write_support()?;
        bail!("pipe the key into this command, for example from a password manager; typing it here would show it");
    }
    let code = set(
        provider,
        if_absent,
        inside_agent_command(),
        &mut stdin.lock(),
        &NativeKeyStore,
        removal_record::from_env,
    )?;
    if code == ALREADY_STORED_EXIT {
        eprintln!("A key is already stored for {provider}; it was left as it is.");
    } else {
        println!("Saved the key for {provider}.");
    }
    Ok(ExitCode::from(code))
}

pub(crate) fn cmd_remove(provider: &str, extra: &[String]) -> Result<()> {
    refuse_extra(extra)?;
    remove(
        provider,
        inside_agent_command(),
        &NativeKeyStore,
        removal_record::from_env,
    )?;
    println!("No key is stored for {provider} now.");
    Ok(())
}

#[cfg(test)]
#[path = "key_store/test_store.rs"]
mod test_store;

#[cfg(test)]
#[path = "key_store/tests.rs"]
mod tests;
