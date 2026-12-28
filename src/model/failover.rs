//! Ordered provider failover with per-route breakers and optional key pools.

use super::catalog::find_provider;
use super::circuit_breaker::{AttemptOutcome, CircuitBreaker, ProviderHealthState};
use super::credential_pool::{Clock, CredentialPool, Lease, Secret};
use super::provider::{
    ChatMessage, ChatProvider, ChatUsage, ModelInfo, ProviderHealth, RuntimeKind,
};
use super::provider_error::{ProviderError, ProviderErrorKind};
use super::tool::{StreamOutcome, ToolSpec};
use anyhow::{anyhow, Result};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod attempt;
mod auth;
mod policy;
use attempt::RouteAttempt;
use auth::{auth_error, rejects_key, KeyAccess, PrimaryCredentials};
pub use policy::FailoverPolicy;

pub struct FallbackRoute {
    pub provider: Arc<dyn ChatProvider>,
    pub model: String,
    pub api_key: Option<Secret>,
    /// When set, keys come exclusively from this pool.
    pub pool: Option<Arc<CredentialPool>>,
}

struct Route {
    provider: Arc<dyn ChatProvider>,
    model: Option<String>,
    api_key: Option<Secret>,
    pool: Option<Arc<CredentialPool>>,
    breaker: Mutex<CircuitBreaker>,
}

pub struct FailoverProvider {
    routes: Vec<Route>,
    primary_credentials: PrimaryCredentials,
    policy: FailoverPolicy,
    wait: Box<dyn Fn(Duration) + Send + Sync>,
}

struct Turn<'a> {
    api_key: Option<&'a str>,
    model: &'a str,
    system: Option<&'a str>,
    messages: &'a [ChatMessage],
    tools: &'a [ToolSpec],
}

enum RouteOutcome {
    Done(ChatUsage, StreamOutcome),
    Next(anyhow::Error),
    Stop(anyhow::Error),
    CredentialRejected,
    ModelForbidden,
    Blocked,
}

impl RouteOutcome {
    fn after_failure(error: ProviderError) -> Self {
        let fallback = error.kind.hint().fallback_provider;
        let error = anyhow::Error::new(error);
        if fallback {
            Self::Next(error)
        } else {
            Self::Stop(error)
        }
    }
}

impl FailoverProvider {
    /// The caller supplies time and the wait operation used for inline retries.
    pub fn new(
        primary: Arc<dyn ChatProvider>,
        fallbacks: Vec<FallbackRoute>,
        policy: FailoverPolicy,
        clock: Arc<dyn Clock>,
        wait: impl Fn(Duration) + Send + Sync + 'static,
    ) -> Self {
        let mut routes = vec![Route {
            provider: primary,
            model: None,
            api_key: None,
            pool: None,
            breaker: Mutex::new(CircuitBreaker::with_clock(clock.clone())),
        }];
        routes.extend(fallbacks.into_iter().map(|fallback| Route {
            provider: fallback.provider,
            model: Some(fallback.model),
            api_key: fallback.api_key,
            pool: fallback.pool,
            breaker: Mutex::new(CircuitBreaker::with_clock(clock.clone())),
        }));
        Self {
            routes,
            primary_credentials: PrimaryCredentials::new(clock),
            policy,
            wait: Box::new(wait),
        }
    }

    pub fn with_primary_pool(mut self, pool: Arc<CredentialPool>) -> Self {
        self.routes[0].pool = Some(pool);
        self
    }
}

impl ChatProvider for FailoverProvider {
    fn name(&self) -> &str {
        self.routes[0].provider.name()
    }

    fn default_model(&self) -> &str {
        self.routes[0].provider.default_model()
    }

    fn requires_key(&self) -> bool {
        self.routes[0].provider.requires_key()
    }

    fn env_var(&self) -> &str {
        self.routes[0].provider.env_var()
    }

    fn runtime_kind(&self) -> RuntimeKind {
        self.routes[0].provider.runtime_kind()
    }

    fn supports_tool_calling(&self) -> bool {
        self.routes[0].provider.supports_tool_calling()
    }

    fn supports_vision(&self) -> bool {
        self.routes[0].provider.supports_vision()
    }

    fn list_models(&self, api_key: Option<&str>) -> Result<Vec<ModelInfo>> {
        self.check_primary_key(api_key)?;
        let primary = &self.routes[0];
        primary.provider.list_models(api_key).map_err(|error| {
            if primary.pool.is_none() && auth_error(&error).is_some_and(rejects_key) {
                if let Err(error) = self.primary_credentials.reject(api_key) {
                    return error;
                }
            }
            ProviderError::safe_error(&error, "provider model list failed")
        })
    }

    fn health(&self, api_key: Option<&str>) -> ProviderHealth {
        if let Err(error) = self.check_primary_key(api_key) {
            return ProviderHealth::Unavailable(error.to_string());
        }
        self.routes[0]
            .provider
            .health(api_key)
            .without_backend_detail()
    }

    fn stream_chat(
        &self,
        api_key: Option<&str>,
        model: &str,
        system: Option<&str>,
        messages: &[ChatMessage],
        tools: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<(ChatUsage, StreamOutcome)> {
        let turn = Turn {
            api_key,
            model,
            system,
            messages,
            tools,
        };
        let mut tried = Vec::new();
        let mut last_error = None;
        for (index, route) in self.routes.iter().enumerate() {
            let label = route.label(index);
            match self.run_route(route, &turn, on_chunk) {
                RouteOutcome::Done(usage, outcome) => return Ok((usage, outcome)),
                RouteOutcome::Stop(error) => return Err(error),
                RouteOutcome::Next(error) => {
                    let reason = error.downcast_ref::<ProviderError>().map_or_else(
                        || format!("{label} ({error})"),
                        |typed| format!("{label} ({:?}). {}", typed.kind, typed.kind.guidance()),
                    );
                    tried.push(reason);
                    last_error = Some(error);
                }
                RouteOutcome::CredentialRejected => tried.push(format!(
                    "{label} (credential disabled). Supply a different key."
                )),
                RouteOutcome::ModelForbidden => tried.push(format!(
                    "{label} (credential cooling down for this model). Check the key's model permissions."
                )),
                RouteOutcome::Blocked => {
                    tried.push(format!("{label} ({})", route.blocked_reason()))
                }
            }
        }
        let tried = tried.join(", ");
        Err(match last_error {
            Some(error) => error.context(format!("all providers failed, tried: {tried}")),
            None => anyhow!("no provider available: {tried}"),
        })
    }
}

impl FailoverProvider {
    fn run_route(
        &self,
        route: &Route,
        turn: &Turn<'_>,
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> RouteOutcome {
        let (default_key, model) = match &route.model {
            None => (turn.api_key, turn.model),
            Some(model) => (route.api_key.as_ref().map(Secret::expose), model.as_str()),
        };
        let caller_key = route.model.is_none() && route.pool.is_none();
        let mut lease = None;
        let mut last_failure = None;
        let mut rejected = Vec::new();
        let mut attempt_number = 1;
        loop {
            if caller_key {
                match self.primary_credentials.chat_access(default_key, model) {
                    Ok(KeyAccess::Rejected) => return RouteOutcome::CredentialRejected,
                    Ok(KeyAccess::CoolingDown) => return RouteOutcome::ModelForbidden,
                    Ok(KeyAccess::Available) => {}
                    Err(error) => return RouteOutcome::Stop(error),
                }
            }
            let Some(attempt) = RouteAttempt::acquire(&route.breaker) else {
                return last_failure.map_or(RouteOutcome::Blocked, RouteOutcome::after_failure);
            };
            if let Some(pool) = &route.pool {
                if lease.is_none() {
                    lease = pool.acquire();
                }
                if lease.as_ref().is_none_or(|lease| !pool.is_usable(lease)) {
                    return last_failure.map_or_else(
                        || RouteOutcome::Next(anyhow!("no usable credential")),
                        RouteOutcome::after_failure,
                    );
                }
            }
            let key = lease.as_ref().map(Lease::secret).or(default_key);
            if route.provider.requires_key() && key.is_none_or(|key| key.trim().is_empty()) {
                return RouteOutcome::Stop(anyhow!("required provider credential is missing"));
            }

            let mut emitted = false;
            let mut callback_failed = false;
            let result = route.provider.stream_chat(
                key,
                model,
                turn.system,
                turn.messages,
                turn.tools,
                &mut |chunk| {
                    emitted = true;
                    if callback_failed || on_chunk(chunk).is_err() {
                        callback_failed = true;
                        return Err(anyhow!("stream output callback failed"));
                    }
                    Ok(())
                },
            );
            let auth_error = result.as_ref().err().and_then(auth_error);
            if caller_key {
                if let Some(typed) = auth_error {
                    if let Err(error) = self.primary_credentials.report_chat(key, model, typed) {
                        return RouteOutcome::Stop(error);
                    }
                }
            }
            if callback_failed {
                if let Some(typed) = auth_error {
                    if let (Some(pool), Some(current)) = (&route.pool, lease.as_ref()) {
                        pool.report(current, typed);
                    } else if !caller_key {
                        attempt.finish(AttemptOutcome::Failure(Some(401)));
                    }
                }
                return RouteOutcome::Stop(anyhow!("stream output callback failed"));
            }

            let error = match result {
                Ok((_, StreamOutcome::ToolCalls(_))) if turn.tools.is_empty() => {
                    return RouteOutcome::Stop(anyhow!(
                        "provider returned tool calls without tools"
                    ));
                }
                Ok((usage, outcome)) => {
                    attempt.finish(AttemptOutcome::Success);
                    return RouteOutcome::Done(usage, outcome);
                }
                Err(error) => error,
            };
            let Some(typed) = error.downcast_ref::<ProviderError>() else {
                return RouteOutcome::Stop(anyhow!(
                    "provider call failed without a classified error"
                ));
            };

            let hint = typed.kind.hint();
            let output_locks_route = emitted && !self.policy.allow_failover_after_output;
            if let (Some(pool), Some(current)) = (&route.pool, lease.as_ref()) {
                pool.report(current, typed);
                if hint.rotate_credential && !output_locks_route {
                    rejected.extend(lease.take());
                    lease = pool.acquire_excluding(&rejected);
                    if lease.is_some() {
                        last_failure = Some(typed.clone());
                        continue;
                    }
                }
            }

            let circuit_outcome = match typed.kind {
                ProviderErrorKind::Auth if caller_key || route.pool.is_some() => {
                    AttemptOutcome::NoHealthSignal
                }
                ProviderErrorKind::QuotaExhausted if route.pool.is_some() => {
                    AttemptOutcome::NoHealthSignal
                }
                ProviderErrorKind::Auth => AttemptOutcome::Failure(Some(401)),
                _ => AttemptOutcome::Failure(typed.status),
            };
            attempt.finish(circuit_outcome);
            if output_locks_route {
                return RouteOutcome::Stop(anyhow::Error::new(typed.clone()));
            }

            let wait = self.policy.retry_wait(typed);
            let key_usable = route
                .pool
                .as_ref()
                .is_none_or(|pool| lease.as_ref().is_some_and(|lease| pool.is_usable(lease)));
            if hint.retry_same
                && attempt_number < self.policy.max_attempts_per_route
                && wait <= self.policy.max_inline_wait
                && key_usable
                && route.health_state() == Some(ProviderHealthState::Open)
            {
                last_failure = Some(typed.clone());
                (self.wait)(wait);
                attempt_number += 1;
            } else {
                return RouteOutcome::after_failure(typed.clone());
            }
        }
    }
}

impl Route {
    fn health_state(&self) -> Option<ProviderHealthState> {
        self.breaker
            .lock()
            .ok()
            .map(|breaker| breaker.health_state())
    }

    fn blocked_reason(&self) -> &'static str {
        match self.health_state() {
            Some(ProviderHealthState::Disabled) => {
                "credential disabled. Verify fallback access and revalidate the route"
            }
            Some(ProviderHealthState::Cooldown) => "cooling down or probing",
            _ => "unavailable",
        }
    }

    fn label(&self, index: usize) -> String {
        let position = match index {
            0 => "primary".to_string(),
            1 => "backup".to_string(),
            _ => format!("backup {index}"),
        };
        match find_provider(self.provider.name()) {
            Some(provider) => format!("{position} {}", provider.id),
            None => position,
        }
    }
}

#[cfg(test)]
mod auth_tests;
#[cfg(test)]
mod pool_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
