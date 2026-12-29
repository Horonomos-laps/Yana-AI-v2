//! Turn and capability policy. Trusted adapters supply HALT and the registry.

use super::decision::{command_text, narrow_by_intent};
use super::human_grant::{matching_human_grant, GRANTABLE_CAPABILITY};
use super::level::{app_grant_may_cover, CallFacts, ControlLevel};
use super::{
    AuthorityDecision, AuthorityDenial, AuthorityLayer, LevelStore, RuntimeAuthority,
    ShadowApproval, TurnContext,
};
use crate::capability::command::validate_command;
use crate::capability::file_mutation::canonical_write_target;
use crate::capability::lease::{is_human_grant_subject, LeaseStore};
use crate::model::tool::ToolCall;
use anyhow::Result;
use std::path::Path;
use std::sync::Arc;

mod environment;
pub use environment::{AuthorityEnvironment, HaltStatus, RegisteredCapability};

pub struct YanaAuthorityChain {
    environment: Arc<dyn AuthorityEnvironment>,
    levels: Option<LevelStore>,
}

impl YanaAuthorityChain {
    pub fn new(environment: Arc<dyn AuthorityEnvironment>) -> Self {
        Self {
            environment,
            levels: None,
        }
    }

    pub fn with_level_store(mut self, store: LevelStore) -> Self {
        self.levels = Some(store);
        self
    }

    fn decide(
        &self,
        context: &TurnContext,
        call: &ToolCall,
        human_answered: bool,
    ) -> AuthorityDecision {
        match self.checked_decision(context, call, human_answered) {
            Ok(decision) => decision,
            Err(error) => AuthorityDecision::Deny(AuthorityDenial {
                authority: AuthorityLayer::YanaControlPlane,
                reason: "tool authority could not be verified".into(),
                diagnostic: Some(format!("could not establish tool authority: {error:#}")),
            }),
        }
    }

    fn checked_decision(
        &self,
        context: &TurnContext,
        call: &ToolCall,
        human_answered: bool,
    ) -> Result<AuthorityDecision> {
        if let Err(denial) = self.preflight_turn(context) {
            return Ok(AuthorityDecision::Deny(denial));
        }
        let Some(capability) = self.environment.capability(context, call)? else {
            return Ok(deny("no available canonical capability for this tool"));
        };
        let name = capability.name.as_str();
        if name.trim().is_empty() {
            return Ok(deny(
                "the capability registry returned an empty capability name",
            ));
        }
        if sends_data_out(name) && !self.environment.disclosure_is_shown(call) {
            return Ok(deny(
                "the runtime cannot verify and pin external disclosure for this capability",
            ));
        }
        let command = command_text(call);
        let path = path_argument(call);
        let facts = CallFacts {
            capability: name,
            command: command.as_deref(),
            path: path.as_deref(),
            root: &context.session.repo_root,
            sandboxed: self.environment.commands_are_isolated(),
        };
        if let Some(denial) = protected_floor(&facts) {
            return Ok(denial);
        }
        let allowed = AuthorityDecision::Allow {
            capability: capability.name.clone(),
            lease_id: None,
        };
        if human_answered {
            return if context.human_initiated
                && self.environment.confirmed_approval(context, call)?
            {
                Ok(narrow_by_intent(context, call, allowed))
            } else {
                Ok(deny("no verified human approval for this call"))
            };
        }
        let built_in_approval = sends_data_out(name)
            || matches!(
                name,
                GRANTABLE_CAPABILITY | "file.write" | "file.patch" | "config.write"
            );
        if !capability.requires_human_approval && !built_in_approval {
            return Ok(narrow_by_intent(context, call, allowed));
        }
        let narrowed = narrow_by_intent(context, call, allowed);
        self.approval(context, &facts, narrowed)
    }

    fn approval(
        &self,
        context: &TurnContext,
        facts: &CallFacts<'_>,
        narrowed: AuthorityDecision,
    ) -> Result<AuthorityDecision> {
        // A declaration may narrow an approval, including a matching lease.
        // Check before spending the lease.
        if !matches!(narrowed, AuthorityDecision::Allow { .. }) {
            return Ok(if context.human_initiated {
                narrowed
            } else {
                deny("agent call is outside its declared intent")
            });
        }

        let subject = context
            .agent_id
            .as_deref()
            .filter(|subject| !subject.trim().is_empty() && !is_human_grant_subject(subject));
        if !context.human_initiated {
            return self.delegated_approval(facts, subject);
        }

        let (level, mut diagnostic) = self.control_level(facts.root);
        if level >= ControlLevel::Remember && self.environment.person_present(facts.root)? {
            match self.personal_lease(facts, subject, &context.session.session_id) {
                Ok(Some(id)) => return Ok(allow_lease(facts.capability, id)),
                Ok(None) => {}
                // The person is there: asking them again is safe, and refusing would help nobody.
                Err(error) => {
                    diagnostic = Some(format!("remembered answers were not used: {error:#}"));
                }
            }
        }
        Ok(AuthorityDecision::HumanApprovalRequired {
            authority: AuthorityLayer::YanaControlPlane,
            reason: "the capability requires explicit human approval".into(),
            shadow: ShadowApproval::for_call(level, facts),
            diagnostic,
        })
    }

    fn control_level(&self, root: &Path) -> (ControlLevel, Option<String>) {
        let Some(store) = &self.levels else {
            return (ControlLevel::Strict, None);
        };
        match store.read(root) {
            Ok(record) => (
                record.map_or_else(ControlLevel::default, |record| record.level),
                None,
            ),
            Err(error) => (
                ControlLevel::Strict,
                Some(format!("using strict control level: {error:#}")),
            ),
        }
    }

    fn personal_lease(
        &self,
        facts: &CallFacts<'_>,
        subject: Option<&str>,
        session_id: &str,
    ) -> Result<Option<String>> {
        if let Some(subject) = subject.filter(|_| app_grant_may_cover(facts)) {
            let store = LeaseStore::for_app_grants(facts.root)?;
            if let Some(id) =
                store.try_consume_matching(subject, facts.capability, facts.root, facts.command)?
            {
                return Ok(Some(id));
            }
        }
        match (facts.capability, facts.command) {
            (GRANTABLE_CAPABILITY, Some(command)) => {
                matching_human_grant(facts.root, session_id, command)
            }
            _ => Ok(None),
        }
    }

    fn delegated_approval(
        &self,
        facts: &CallFacts<'_>,
        subject: Option<&str>,
    ) -> Result<AuthorityDecision> {
        // Nobody has seen where such a call goes, so no lease stands in for the person.
        let lease_may_cover =
            facts.capability != "config.write" && !sends_data_out(facts.capability);
        if let Some(subject) = subject.filter(|_| lease_may_cover) {
            if let Some(store) = self.environment.delegated_lease_store(facts.root)? {
                if let Some(id) = store.try_consume_matching(
                    subject,
                    facts.capability,
                    facts.root,
                    facts.command,
                )? {
                    return Ok(allow_lease(facts.capability, id));
                }
            }
        }
        Ok(deny(
            "non-human-initiated call has no trusted matching lease",
        ))
    }
}

impl RuntimeAuthority for YanaAuthorityChain {
    fn preflight_turn(&self, context: &TurnContext) -> Result<(), AuthorityDenial> {
        let diagnostic = match self.environment.halt_status(&context.session.repo_root) {
            Ok(HaltStatus::Clear) => return Ok(()),
            Ok(HaltStatus::Active | HaltStatus::Unknown) => None,
            Err(error) => Some(format!("could not check HALT: {error:#}")),
        };
        Err(AuthorityDenial {
            authority: AuthorityLayer::GiamThi,
            reason: "HALT is active or cannot be proven absent".into(),
            diagnostic,
        })
    }

    fn authorize_tool(&self, context: &TurnContext, call: &ToolCall) -> AuthorityDecision {
        self.decide(context, call, false)
    }

    fn authorize_approved_tool(&self, context: &TurnContext, call: &ToolCall) -> AuthorityDecision {
        self.decide(context, call, true)
    }
}

fn sends_data_out(capability: &str) -> bool {
    matches!(capability, "web.search" | "mcp.call" | "lsp.query")
}

fn protected_floor(facts: &CallFacts<'_>) -> Option<AuthorityDecision> {
    match facts.capability {
        GRANTABLE_CAPABILITY => match facts.command.map(validate_command) {
            None | Some(Err(_)) => Some(deny("the command could not be parsed")),
            Some(Ok(validated)) => validated.guard_verdict.map(deny),
        },
        "file.write" | "file.patch"
            if facts
                .path
                .is_none_or(|path| canonical_write_target(facts.root, path).is_none()) =>
        {
            Some(deny(
                "the write target is protected or could not be verified",
            ))
        }
        _ => None,
    }
}

fn path_argument(call: &ToolCall) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Args {
        path: String,
    }
    serde_json::from_str::<Args>(&call.arguments_json)
        .ok()
        .map(|args| args.path)
}

fn allow_lease(capability: &str, id: String) -> AuthorityDecision {
    AuthorityDecision::Allow {
        capability: capability.into(),
        lease_id: Some(id),
    }
}

fn deny(reason: &str) -> AuthorityDecision {
    AuthorityDecision::Deny(AuthorityDenial {
        authority: AuthorityLayer::YanaControlPlane,
        reason: reason.into(),
        diagnostic: None,
    })
}

#[cfg(test)]
mod tests;
