//! In-memory credential rotation with per-key cooldowns.

use super::provider_error::{ProviderError, ProviderErrorKind};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEFAULT_RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(60);
const MIN_RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(1);
const QUOTA_COOLDOWN: Duration = Duration::from_secs(3600);
pub(super) const FORBIDDEN_COOLDOWN: Duration = Duration::from_secs(3600);

pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// An API key. Access to its value requires an explicit call to `expose`.
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }

    pub fn expose(&self) -> &str {
        std::str::from_utf8(&self.0).expect("secret was constructed from UTF-8")
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Best-effort overwrite. Copies made outside this type are unaffected.
fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}

#[derive(Clone, Copy)]
enum State {
    Available,
    CoolingUntil(Instant),
    Disabled,
}

impl State {
    fn is_available(self, now: Instant) -> bool {
        match self {
            Self::Available => true,
            Self::CoolingUntil(until) => now >= until,
            Self::Disabled => false,
        }
    }

    fn after_failure(self, pause: Option<Duration>, now: Instant) -> Self {
        let Some(until) = pause.and_then(|duration| now.checked_add(duration)) else {
            return Self::Disabled;
        };
        match self {
            Self::Disabled => Self::Disabled,
            Self::CoolingUntil(previous) => Self::CoolingUntil(until.max(previous)),
            Self::Available => Self::CoolingUntil(until),
        }
    }
}

struct Credential {
    id: String,
    secret: Arc<Secret>,
    state: State,
}

struct Inner {
    credentials: Vec<Credential>,
    next: usize,
}

pub struct CredentialPool {
    inner: Mutex<Inner>,
    clock: Arc<dyn Clock>,
}

/// A handle to one key. The ID is a position under the configured pool label.
pub struct Lease {
    id: String,
    secret: Arc<Secret>,
}

impl Lease {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn secret(&self) -> &str {
        self.secret.expose()
    }

    fn matches(&self, secret: &Arc<Secret>) -> bool {
        Arc::ptr_eq(&self.secret, secret)
    }
}

impl fmt::Debug for Lease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Lease(***)")
    }
}

/// Merge the single-key variable and the comma-separated pool in that order.
pub fn parse_keys(single: Option<&str>, pool: Option<&str>) -> Vec<Secret> {
    let candidates = single
        .into_iter()
        .chain(pool.into_iter().flat_map(|list| list.split(',')));
    unique_keys(candidates)
}

fn unique_keys<'a>(candidates: impl IntoIterator<Item = &'a str>) -> Vec<Secret> {
    let mut keys: Vec<Secret> = Vec::new();
    for key in candidates.into_iter().map(str::trim) {
        if !key.is_empty() && !keys.iter().any(|existing| existing.expose() == key) {
            keys.push(Secret::new(key));
        }
    }
    keys
}

impl CredentialPool {
    /// The label is metadata, typically the provider's credential variable name.
    pub fn new(label: &str, keys: Vec<Secret>, clock: Arc<dyn Clock>) -> Self {
        let credentials = unique_keys(keys.iter().map(Secret::expose))
            .into_iter()
            .enumerate()
            .map(|(position, key)| Credential {
                id: format!("{label}#{}", position + 1),
                secret: Arc::new(key),
                state: State::Available,
            })
            .collect();
        Self {
            inner: Mutex::new(Inner {
                credentials,
                next: 0,
            }),
            clock,
        }
    }

    /// Build from injected lookups of `<env_var>` and `<env_var>_POOL`.
    pub fn from_lookup(
        env_var: &str,
        lookup: impl Fn(&str) -> Option<String>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let single = lookup(env_var);
        let pool = lookup(&format!("{env_var}_POOL"));
        Self::new(
            env_var,
            parse_keys(single.as_deref(), pool.as_deref()),
            clock,
        )
    }

    pub fn len(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.credentials.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Next usable key in round-robin order.
    pub fn acquire(&self) -> Option<Lease> {
        self.acquire_excluding(&[])
    }

    // A failed key cannot reenter the same rotation, even after its cooldown.
    pub(super) fn acquire_excluding(&self, excluded: &[Lease]) -> Option<Lease> {
        let mut inner = self.inner.lock().ok()?;
        let now = self.clock.now();
        let count = inner.credentials.len();
        for offset in 0..count {
            let index = (inner.next + offset) % count;
            let credential = &inner.credentials[index];
            if credential.state.is_available(now)
                && !excluded
                    .iter()
                    .any(|lease| lease.matches(&credential.secret))
            {
                let lease = Lease {
                    id: credential.id.clone(),
                    secret: credential.secret.clone(),
                };
                inner.next = (index + 1) % count;
                return Some(lease);
            }
        }
        None
    }

    pub(super) fn is_usable(&self, lease: &Lease) -> bool {
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        let now = self.clock.now();
        inner.credentials.iter().any(|credential| {
            lease.matches(&credential.secret) && credential.state.is_available(now)
        })
    }

    pub fn available(&self) -> usize {
        let Ok(inner) = self.inner.lock() else {
            return 0;
        };
        let now = self.clock.now();
        inner
            .credentials
            .iter()
            .filter(|credential| credential.state.is_available(now))
            .count()
    }

    /// Apply a failure to the issuing pool's key. A later report cannot
    /// shorten an existing cooldown or reactivate a disabled key.
    pub fn report(&self, lease: &Lease, error: &ProviderError) {
        let pause = match error.kind {
            ProviderErrorKind::RateLimited => Some(
                error
                    .retry_after()
                    .unwrap_or(DEFAULT_RATE_LIMIT_COOLDOWN)
                    .max(MIN_RATE_LIMIT_COOLDOWN),
            ),
            ProviderErrorKind::QuotaExhausted => Some(QUOTA_COOLDOWN),
            ProviderErrorKind::Auth if error.status == Some(403) => Some(FORBIDDEN_COOLDOWN),
            ProviderErrorKind::Auth => None,
            _ => return,
        };
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(credential) = inner
                .credentials
                .iter_mut()
                .find(|credential| lease.matches(&credential.secret))
            {
                credential.state = credential.state.after_failure(pause, self.clock.now());
            }
        }
    }
}

#[cfg(test)]
mod tests;
