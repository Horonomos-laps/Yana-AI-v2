//! Workload placement rules that can be checked without host resource data.

use super::catalog::find_provider;
use super::provider::{ProviderId, RuntimeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyRequirement {
    /// No constraint — local or remote both acceptable.
    None,
    /// Local is preferred when available, but a remote candidate is not
    /// rejected outright — the caller's policy decides whether to retry
    /// with a local candidate or accept this one.
    PreferLocal,
    /// Local only. A remote candidate is a hard Reject, not a Defer —
    /// retrying does not change what the content requires.
    RequireLocal,
}

#[derive(Debug, Clone)]
pub struct WorkloadRequest {
    pub privacy: PrivacyRequirement,
    pub offline: bool,
    pub max_cost_usd: Option<f64>,
    /// Set when the caller needs a reviewer distinct from whoever
    /// executed the work (e.g. an independent code-review pass) — the
    /// candidate must not be this same provider.
    pub distinct_from: Option<ProviderId>,
}

pub struct ModelCandidate {
    pub provider_id: ProviderId,
    pub runtime_kind: RuntimeKind,
    /// The estimated cost in USD, when available.
    pub estimated_cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelPlacementVerdict {
    Place,
    Defer,
    Reject,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ModelPlacementDecision {
    pub verdict: ModelPlacementVerdict,
    pub reasons: Vec<String>,
}

/// Apply the workload's structural gates. A local candidate that passes
/// still needs host resource placement before it can run.
pub fn place_model(
    request: &WorkloadRequest,
    candidate: &ModelCandidate,
) -> ModelPlacementDecision {
    let mut reasons = Vec::new();
    for gate in [
        check_privacy,
        check_offline,
        check_distinct_provider,
        check_cost,
    ] {
        if let Some(verdict) = gate(request, candidate, &mut reasons) {
            return ModelPlacementDecision { verdict, reasons };
        }
    }
    let verdict = match candidate.runtime_kind {
        RuntimeKind::Remote => ModelPlacementVerdict::Place,
        RuntimeKind::Local => {
            reasons.push("resource: local candidate needs host resource checks".into());
            ModelPlacementVerdict::Defer
        }
    };
    ModelPlacementDecision { verdict, reasons }
}

fn check_privacy(
    request: &WorkloadRequest,
    candidate: &ModelCandidate,
    reasons: &mut Vec<String>,
) -> Option<ModelPlacementVerdict> {
    match request.privacy {
        PrivacyRequirement::None => None,
        PrivacyRequirement::PreferLocal if candidate.runtime_kind == RuntimeKind::Remote => {
            reasons.push("privacy: local preferred but not required; candidate is remote".into());
            None
        }
        PrivacyRequirement::PreferLocal => {
            reasons.push("privacy: local preferred and satisfied".into());
            None
        }
        PrivacyRequirement::RequireLocal if candidate.runtime_kind == RuntimeKind::Remote => {
            reasons.push("privacy: local required, candidate is remote".into());
            Some(ModelPlacementVerdict::Reject)
        }
        PrivacyRequirement::RequireLocal => {
            reasons.push("privacy: local required and satisfied".into());
            None
        }
    }
}

fn check_offline(
    request: &WorkloadRequest,
    candidate: &ModelCandidate,
    reasons: &mut Vec<String>,
) -> Option<ModelPlacementVerdict> {
    if request.offline && candidate.runtime_kind == RuntimeKind::Remote {
        reasons.push("offline: requested, candidate is remote".into());
        return Some(ModelPlacementVerdict::Reject);
    }
    None
}

fn check_distinct_provider(
    request: &WorkloadRequest,
    candidate: &ModelCandidate,
    reasons: &mut Vec<String>,
) -> Option<ModelPlacementVerdict> {
    let executor = request.distinct_from.as_ref()?;
    fn canonical_id(id: &ProviderId) -> &str {
        find_provider(&id.0).map_or(id.0.trim(), |provider| provider.id)
    }

    if canonical_id(executor).eq_ignore_ascii_case(canonical_id(&candidate.provider_id)) {
        reasons.push("distinct-provider: candidate is the same provider as the executor".into());
        return Some(ModelPlacementVerdict::Reject);
    }
    reasons.push("distinct-provider: candidate differs from the executor".into());
    None
}

fn check_cost(
    request: &WorkloadRequest,
    candidate: &ModelCandidate,
    reasons: &mut Vec<String>,
) -> Option<ModelPlacementVerdict> {
    let max = request.max_cost_usd?;
    if !max.is_finite() || max < 0.0 {
        reasons.push("cost: budget must be finite and nonnegative".into());
        return Some(ModelPlacementVerdict::Reject);
    }
    let Some(estimated) = candidate
        .estimated_cost_usd
        .filter(|cost| cost.is_finite() && *cost >= 0.0)
    else {
        reasons.push("cost: cannot verify the budget without a valid estimate".into());
        return Some(ModelPlacementVerdict::Reject);
    };
    if estimated > max {
        reasons.push(format!("cost: estimated ${estimated:.6} > max ${max:.6}"));
        return Some(ModelPlacementVerdict::Reject);
    }
    reasons.push(format!("cost: estimated ${estimated:.6} <= max ${max:.6}"));
    None
}

#[cfg(test)]
mod tests;
