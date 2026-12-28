use super::*;

fn base_request() -> WorkloadRequest {
    WorkloadRequest {
        privacy: PrivacyRequirement::None,
        offline: false,
        max_cost_usd: None,
        distinct_from: None,
    }
}

#[test]
fn require_local_rejects_a_remote_candidate() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: None,
    };
    let request = WorkloadRequest {
        privacy: PrivacyRequirement::RequireLocal,
        ..base_request()
    };
    let decision = place_model(&request, &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Reject);
}

#[test]
fn offline_rejects_a_remote_candidate() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: None,
    };
    let request = WorkloadRequest {
        offline: true,
        ..base_request()
    };
    let decision = place_model(&request, &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Reject);
}

#[test]
fn distinct_from_rejects_the_same_provider_as_executor() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: None,
    };
    let request = WorkloadRequest {
        distinct_from: Some(ProviderId::from("anthropic")),
        ..base_request()
    };
    let decision = place_model(&request, &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Reject);
}

#[test]
fn distinct_from_allows_a_different_provider() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("openai"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: None,
    };
    let request = WorkloadRequest {
        distinct_from: Some(ProviderId::from("anthropic")),
        ..base_request()
    };
    let decision = place_model(&request, &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Place);
}

#[test]
fn cost_over_budget_rejects() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: Some(5.0),
    };
    let request = WorkloadRequest {
        max_cost_usd: Some(1.0),
        ..base_request()
    };
    let decision = place_model(&request, &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Reject);
}

#[test]
fn missing_cost_estimate_cannot_satisfy_a_budget() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: None,
    };
    let request = WorkloadRequest {
        max_cost_usd: Some(1.0),
        ..base_request()
    };
    let decision = place_model(&request, &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Reject);
}

#[test]
fn remote_candidate_can_be_placed_without_host_data() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: None,
    };
    let decision = place_model(&base_request(), &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Place);
}

#[test]
fn aliases_of_the_executor_are_not_distinct_providers() {
    let request = WorkloadRequest {
        distinct_from: Some(ProviderId::from(" Claude ")),
        ..base_request()
    };
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: None,
    };
    assert_eq!(
        place_model(&request, &candidate).verdict,
        ModelPlacementVerdict::Reject
    );
}

#[test]
fn invalid_costs_cannot_satisfy_a_budget() {
    let mut request = WorkloadRequest {
        max_cost_usd: Some(1.0),
        ..base_request()
    };
    let mut candidate = ModelCandidate {
        provider_id: ProviderId::from("anthropic"),
        runtime_kind: RuntimeKind::Remote,
        estimated_cost_usd: Some(0.5),
    };
    assert_eq!(
        place_model(&request, &candidate).verdict,
        ModelPlacementVerdict::Place
    );
    for invalid in [f64::NAN, f64::INFINITY, -1.0] {
        request.max_cost_usd = Some(invalid);
        assert_eq!(
            place_model(&request, &candidate).verdict,
            ModelPlacementVerdict::Reject
        );
        request.max_cost_usd = Some(1.0);
        candidate.estimated_cost_usd = Some(invalid);
        assert_eq!(
            place_model(&request, &candidate).verdict,
            ModelPlacementVerdict::Reject
        );
        candidate.estimated_cost_usd = Some(0.5);
    }
}

#[test]
fn a_local_candidate_defers_pending_resource_checks() {
    let candidate = ModelCandidate {
        provider_id: ProviderId::from("ollama"),
        runtime_kind: RuntimeKind::Local,
        estimated_cost_usd: None,
    };
    let decision = place_model(&base_request(), &candidate);
    assert_eq!(decision.verdict, ModelPlacementVerdict::Defer);
    assert!(decision.reasons[0].contains("needs host resource checks"));
}
