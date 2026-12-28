//! Rejection of caller credentials and explicit fallback revalidation.

use super::FailoverProvider;
use crate::model::credential_pool::Secret;
use crate::model::provider_error::{ProviderError, ProviderErrorKind};
use anyhow::{anyhow, Result};
use std::sync::{Mutex, MutexGuard};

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

/// Caller-supplied credentials stay rejected for the life of the router.
#[derive(Default)]
pub(super) struct PrimaryCredentials(Mutex<Vec<Option<Secret>>>);

impl PrimaryCredentials {
    pub(super) fn is_rejected(&self, key: Option<&str>) -> Result<bool> {
        Ok(contains(&self.lock()?, key))
    }

    pub(super) fn reject(&self, key: Option<&str>) -> Result<()> {
        let mut rejected = self.lock()?;
        if !contains(&rejected, key) {
            rejected.push(key.map(Secret::new));
        }
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, Vec<Option<Secret>>>> {
        self.0
            .lock()
            .map_err(|_| anyhow!("primary credential state is unavailable"))
    }
}

fn contains(rejected: &[Option<Secret>], key: Option<&str>) -> bool {
    rejected
        .iter()
        .any(|entry| entry.as_ref().map(Secret::expose) == key)
}
