//! Assemble a provider chain using caller-supplied constructors, keys and time.

use super::catalog::find_provider;
use super::credential_pool::{parse_keys, Clock, CredentialPool, Secret};
use super::failover::{FailoverPolicy, FailoverProvider, FallbackRoute};
use super::provider::ChatProvider;
use std::sync::Arc;
use std::time::Duration;

pub type EnvLookup<'a> = &'a dyn Fn(&str) -> Option<String>;
pub type ProviderSelect<'a> = &'a dyn Fn(&str) -> Result<Arc<dyn ChatProvider>, String>;

pub struct Wiring {
    pub provider: Arc<dyn ChatProvider>,
    pub notes: Vec<String>,
    failover: Option<Arc<FailoverProvider>>,
}

impl Wiring {
    /// Revalidate an unpooled fallback by its zero-based index in the assembled chain.
    /// Skipped configuration entries have no route index.
    pub fn revalidate_fallback(&self, index: usize) -> anyhow::Result<bool> {
        self.failover
            .as_ref()
            .map_or(Ok(false), |router| router.revalidate_fallback(index))
    }
}

/// Prefer the single key, then the first nonblank pool key.
pub fn resolve_primary_key(env_var: &str, lookup: EnvLookup<'_>) -> Option<Secret> {
    if env_var.is_empty() {
        return None;
    }
    let single = lookup(env_var);
    let pool = lookup_pool(env_var, lookup);
    parse_keys(single.as_deref(), pool.as_deref())
        .into_iter()
        .next()
}

fn lookup_pool(env_var: &str, lookup: EnvLookup<'_>) -> Option<String> {
    lookup(&format!("{env_var}_POOL")).filter(|value| !value.trim().is_empty())
}

fn primary_pool(
    provider: &dyn ChatProvider,
    lookup: EnvLookup<'_>,
    clock: Arc<dyn Clock>,
) -> Option<Arc<CredentialPool>> {
    let var = provider.env_var();
    if !provider.requires_key() || var.is_empty() {
        return None;
    }
    let pool = lookup_pool(var, lookup)?;
    let single = lookup(var);
    let keys = parse_keys(single.as_deref(), Some(&pool));
    Some(Arc::new(CredentialPool::new(var, keys, clock)))
}

fn provider_id(provider: &dyn ChatProvider) -> &str {
    let name = provider.name();
    find_provider(name).map_or(name, |entry| entry.id)
}

fn build_fallback(
    name: &str,
    primary: &dyn ChatProvider,
    fallbacks: &[FallbackRoute],
    select: ProviderSelect<'_>,
    lookup: EnvLookup<'_>,
    clock: Arc<dyn Clock>,
) -> Result<FallbackRoute, String> {
    let provider = select(name).map_err(|_| "provider could not be selected")?;
    let id = provider_id(&*provider);
    if provider_id(primary).eq_ignore_ascii_case(id) {
        return Err("same as the primary provider".into());
    }
    if fallbacks
        .iter()
        .any(|route| provider_id(&*route.provider).eq_ignore_ascii_case(id))
    {
        return Err("listed more than once".into());
    }

    let (api_key, pool) = if provider.requires_key() {
        let var = provider.env_var();
        if var.is_empty() {
            return Err("provider has no credential variable".into());
        }
        let single = lookup(var);
        let configured_pool = lookup_pool(var, lookup);
        let keys = parse_keys(single.as_deref(), configured_pool.as_deref());
        if keys.is_empty() {
            let variable = find_provider(id).and_then(|entry| entry.env_var);
            return Err(variable.map_or_else(
                || "no credential configured".into(),
                |var| format!("no credential configured in {var} or {var}_POOL"),
            ));
        }
        if configured_pool.is_some() {
            (None, Some(Arc::new(CredentialPool::new(var, keys, clock))))
        } else {
            (keys.into_iter().next(), None)
        }
    } else {
        (None, None)
    };
    Ok(FallbackRoute {
        model: provider.default_model().to_string(),
        provider,
        api_key,
        pool,
    })
}

pub fn assemble(
    primary: Arc<dyn ChatProvider>,
    fallback_names: &[String],
    select: ProviderSelect<'_>,
    lookup: EnvLookup<'_>,
    clock: Arc<dyn Clock>,
    wait: impl Fn(Duration) + Send + Sync + 'static,
) -> Wiring {
    let mut notes = Vec::new();
    let mut fallbacks = Vec::new();
    for (index, name) in fallback_names.iter().enumerate() {
        match build_fallback(name, &*primary, &fallbacks, select, lookup, clock.clone()) {
            Ok(route) => fallbacks.push(route),
            Err(reason) => {
                let label = find_provider(name).map_or_else(
                    || format!("fallback entry {}", index + 1),
                    |entry| format!("fallback {}", entry.id),
                );
                notes.push(format!("{label} skipped. {reason}."));
            }
        }
    }
    let pool = primary_pool(&*primary, lookup, clock.clone());
    if pool.is_none() && fallbacks.is_empty() {
        return Wiring {
            provider: primary,
            notes,
            failover: None,
        };
    }

    let mut chain = vec![find_provider(primary.name()).map_or("primary", |entry| entry.id)];
    chain.extend(
        fallbacks
            .iter()
            .map(|route| find_provider(route.provider.name()).map_or("fallback", |entry| entry.id)),
    );
    notes.push(format!("Failover enabled for {}.", chain.join(" -> ")));
    let mut router =
        FailoverProvider::new(primary, fallbacks, FailoverPolicy::default(), clock, wait);
    if let Some(pool) = pool {
        if pool.is_empty() {
            notes.push("The configured primary pool contains no usable key.".into());
        }
        router = router.with_primary_pool(pool);
    }
    let router = Arc::new(router);
    Wiring {
        provider: router.clone(),
        notes,
        failover: Some(router),
    }
}

#[cfg(test)]
mod tests;
