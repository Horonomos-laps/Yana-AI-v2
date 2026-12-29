use super::{AuthorityDecisionReceipt, ExecutionReceipt};
use crate::runtime::receipt::{ExecutionOutcome, ReceiptDecision};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RelationshipProblem {
    pub code: &'static str,
    pub detail: String,
}

pub(super) fn check(
    decisions: &[AuthorityDecisionReceipt],
    executions: &[ExecutionReceipt],
) -> Vec<RelationshipProblem> {
    let mut problems = Vec::new();
    let mut by_id = BTreeMap::new();
    for decision in decisions {
        if by_id
            .insert(decision.decision_id.as_str(), decision)
            .is_some()
        {
            problems.push(RelationshipProblem {
                code: "duplicate_decision_id",
                detail: format!("decision {} occurs more than once", decision.decision_id),
            });
        }
    }
    for execution in executions {
        if let Some(problem) = check_decision(execution, &by_id) {
            problems.push(problem);
        }
    }
    check_lifecycle(executions, &mut problems);
    problems
}

fn check_decision(
    execution: &ExecutionReceipt,
    decisions: &BTreeMap<&str, &AuthorityDecisionReceipt>,
) -> Option<RelationshipProblem> {
    let problem = |code, detail| Some(RelationshipProblem { code, detail });
    let id = &execution.invocation_id;
    let Some(decision_id) = execution.authority_decision_id.as_deref() else {
        return problem(
            "execution_without_decision_link",
            format!("execution {id} has no decision link"),
        );
    };
    let Some(decision) = decisions.get(decision_id) else {
        return problem(
            "execution_decision_missing",
            format!("execution {id} references missing decision {decision_id}"),
        );
    };
    if decision.decision != ReceiptDecision::Allow {
        return problem(
            "execution_not_allowed",
            format!(
                "execution {id} references decision {decision_id} ({:?})",
                decision.decision
            ),
        );
    }
    if decision.turn_id != execution.turn_id
        || decision.subject != execution.subject
        || decision.workspace != execution.workspace
    {
        return problem("execution_mismatch", format!("execution {id} disagrees with decision {decision_id} on turn, subject or workspace"));
    }
    if execution.started_at < decision.timestamp {
        return problem(
            "execution_before_decision",
            format!("execution {id} started before decision {decision_id}"),
        );
    }
    None
}

fn check_lifecycle(executions: &[ExecutionReceipt], problems: &mut Vec<RelationshipProblem>) {
    let mut started = BTreeMap::new();
    let mut finished = BTreeSet::new();
    for execution in executions {
        let id = execution.invocation_id.as_str();
        if execution.outcome == ExecutionOutcome::Started {
            if started.insert(id, execution).is_some() || finished.contains(id) {
                problems.push(RelationshipProblem {
                    code: "duplicate_execution_start",
                    detail: format!("execution {id} has multiple starts"),
                });
            }
        } else if execution.sig.is_some() {
            match started.remove(id) {
                None => problems.push(RelationshipProblem {
                    code: "execution_without_start",
                    detail: format!("execution {id} has no earlier start"),
                }),
                Some(start) if !same_invocation(start, execution) => {
                    problems.push(RelationshipProblem {
                        code: "execution_completion_mismatch",
                        detail: format!("completion of execution {id} disagrees with its start"),
                    })
                }
                Some(_) => (),
            }
            if !finished.insert(id) {
                problems.push(RelationshipProblem {
                    code: "duplicate_execution_completion",
                    detail: format!("execution {id} has multiple completions"),
                });
            }
        }
    }
    for id in started.keys() {
        problems.push(RelationshipProblem {
            code: "execution_incomplete",
            detail: format!("execution {id} has a start without a completion"),
        });
    }
}

fn same_invocation(start: &ExecutionReceipt, completion: &ExecutionReceipt) -> bool {
    start.authority_decision_id == completion.authority_decision_id
        && start.turn_id == completion.turn_id
        && start.subject == completion.subject
        && start.capability_id == completion.capability_id
        && start.workspace == completion.workspace
        && start.input_hash == completion.input_hash
        && start.started_at == completion.started_at
        && completion.completed_at >= start.started_at
}
