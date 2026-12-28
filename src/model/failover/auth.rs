//! Rejection of caller credentials and explicit fallback revalidation.

use super::FailoverProvider;
use crate::model::credential_pool::{Clock, Secret, FORBIDDEN_COOLDOWN};
use crate::model::provider_error::{ProviderError, ProviderErrorKind};
use anyhow::{anyhow, Result};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

impl FailoverProvider {
    /// Let an unpooled fallback try its configured credential again after an
    /// operator has verified it. The index is zero-based among fallback routes.
    /// Returns whether an auth-disabled fallback was reenabled.
    pub fn revalidate_fallback(&self, index: usize) -> Result<bool> {
        let Some(route) = self.routes[1..].get(index) else {
            return Ok(false);
        };
        if route.pool.is_some() {
            return Ok(false);
        }
        let mut breaker = route
            .breaker
            .lock()
            .map_err(|_| anyhow!("fallback circuit state is unavailable"))?;
        let was_disabled = !breaker.credential_valid();
        breaker.set_credential_valid(true);
        Ok(was_disabled)
    }

    pub(super) fn check_primary_key(&self, key: Option<&str>) -> Result<()> {
        if self.routes[0].pool.is_none() && self.primary_credentials.is_rejected(key)? {
            return Err(anyhow!("credential disabled after rejection. Check the key and its access, then supply a different key."));
        }
        Ok(())
    }
}

pub(super) fn auth_error(error: &anyhow::Error) -> Option<&ProviderError> {
    error
        .downcast_ref::<ProviderError>()
        .filter(|typed| typed.kind == ProviderErrorKind::Auth)
}

pub(super) fn rejects_key(error: &ProviderError) -> bool {
    error.kind == ProviderErrorKind::Auth && matches!(error.status, Some(400 | 401))
}

pub(super) enum KeyAccess {
    Available,
    Rejected,
    CoolingDown,
}

pub(super) struct PrimaryCredentials {
    clock: Arc<dyn Clock>,
    state: Mutex<CredentialState>,
}

#[derive(Default)]
struct CredentialState {
    rejected: Vec<Option<Secret>>,
    forbidden: Vec<ModelCooldown>,
}

struct ModelCooldown {
    key: Option<Secret>,
    model: String,
    until: Instant,
}

impl PrimaryCredentials {
    pub(super) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::default(),
        }
    }

    pub(super) fn is_rejected(&self, key: Option<&str>) -> Result<bool> {
        Ok(self
            .lock()?
            .rejected
            .iter()
            .any(|entry| same_key(entry, key)))
    }

    pub(super) fn chat_access(&self, key: Option<&str>, model: &str) -> Result<KeyAccess> {
        let mut state = self.lock()?;
        let now = self.clock.now();
        state.forbidden.retain(|entry| now < entry.until);
        if state.rejected.iter().any(|entry| same_key(entry, key)) {
            Ok(KeyAccess::Rejected)
        } else if state
            .forbidden
            .iter()
            .any(|entry| entry.matches(key, model))
        {
            Ok(KeyAccess::CoolingDown)
        } else {
            Ok(KeyAccess::Available)
        }
    }

    pub(super) fn reject(&self, key: Option<&str>) -> Result<()> {
        let mut state = self.lock()?;
        if !state.rejected.iter().any(|entry| same_key(entry, key)) {
            state.rejected.push(key.map(Secret::new));
            state.forbidden.retain(|entry| !same_key(&entry.key, key));
        }
        Ok(())
    }

    pub(super) fn report_chat(
        &self,
        key: Option<&str>,
        model: &str,
        error: &ProviderError,
    ) -> Result<()> {
        if rejects_key(error) {
            return self.reject(key);
        }
        if error.status == Some(403) {
            let mut state = self.lock()?;
            let until = self
                .clock
                .now()
                .checked_add(FORBIDDEN_COOLDOWN)
                .ok_or_else(|| anyhow!("primary credential cooldown exceeds the clock range"))?;
            if let Some(entry) = state
                .forbidden
                .iter_mut()
                .find(|entry| entry.matches(key, model))
            {
                entry.until = entry.until.max(until);
            } else if !state.rejected.iter().any(|entry| same_key(entry, key)) {
                state.forbidden.push(ModelCooldown {
                    key: key.map(Secret::new),
                    model: model.to_string(),
                    until,
                });
            }
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, CredentialState>> {
        self.state
            .lock()
            .map_err(|_| anyhow!("primary credential state is unavailable"))
    }
}

impl ModelCooldown {
    fn matches(&self, key: Option<&str>, model: &str) -> bool {
        self.model == model && same_key(&self.key, key)
    }
}

fn same_key(entry: &Option<Secret>, key: Option<&str>) -> bool {
    entry.as_ref().map(Secret::expose) == key
}
