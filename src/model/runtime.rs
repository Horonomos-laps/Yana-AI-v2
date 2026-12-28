//! Identify local model engines and report the health of an injected provider.

use super::catalog::find_provider;
use super::provider::{ChatProvider, ProviderHealth, ProviderId, RuntimeKind};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalRuntimeKind {
    Ollama,
    LmStudio,
    LlamaCpp,
    TurboFieldfare,
    AirLlm,
}

/// Returns a concrete engine for recognized provider names and aliases.
pub fn local_runtime_kind(provider_name: &str) -> Option<LocalRuntimeKind> {
    match find_provider(provider_name)?.id {
        "ollama" => Some(LocalRuntimeKind::Ollama),
        "lmstudio" => Some(LocalRuntimeKind::LmStudio),
        "llamacpp" => Some(LocalRuntimeKind::LlamaCpp),
        "turbofieldfare" => Some(LocalRuntimeKind::TurboFieldfare),
        "airllm" => Some(LocalRuntimeKind::AirLlm),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RuntimeStatus {
    pub provider_id: ProviderId,
    pub runtime_kind: RuntimeKind,
    pub local_runtime: Option<LocalRuntimeKind>,
    pub health: ProviderHealthReport,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "detail")]
pub enum ProviderHealthReport {
    Checking,
    Ready,
    Unavailable(String),
}

impl From<ProviderHealth> for ProviderHealthReport {
    fn from(health: ProviderHealth) -> Self {
        match health.without_backend_detail() {
            ProviderHealth::Checking => Self::Checking,
            ProviderHealth::Ready => Self::Ready,
            ProviderHealth::Unavailable(detail) => Self::Unavailable(detail),
        }
    }
}

pub fn probe(provider: &dyn ChatProvider, api_key: Option<&str>) -> RuntimeStatus {
    let (provider_id, runtime_kind, local_runtime) = identity(provider);
    RuntimeStatus {
        provider_id,
        runtime_kind,
        local_runtime,
        health: provider.health(api_key).into(),
    }
}

pub(super) fn identity(
    provider: &dyn ChatProvider,
) -> (ProviderId, RuntimeKind, Option<LocalRuntimeKind>) {
    let name = provider.name();
    let kind = provider.runtime_kind();
    let id = ProviderId::from(find_provider(name).map_or(name, |entry| entry.id));
    let local_runtime = if kind == RuntimeKind::Local {
        local_runtime_kind(name)
    } else {
        None
    };
    (id, kind, local_runtime)
}

#[cfg(test)]
mod tests;
