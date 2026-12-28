use super::{ShadowApproval, TurnContext};
use crate::model::tool::ToolCall;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IntentDeclaration {
    pub declared_capabilities: Vec<String>,
    pub declared_scope: Vec<String>,
    pub declared_reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityLayer {
    GiamThi,
    YanaControlPlane,
}

impl AuthorityLayer {
    pub fn label(self) -> &'static str {
        match self {
            Self::GiamThi => "giam_thi",
            Self::YanaControlPlane => "yana_control_plane",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityDenial {
    pub authority: AuthorityLayer,
    pub reason: String,
    /// Internal detail for the caller's UI, excluded from tool results.
    pub diagnostic: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorityDecision {
    Allow {
        capability: String,
        lease_id: Option<String>,
    },
    HumanApprovalRequired {
        authority: AuthorityLayer,
        reason: String,
        shadow: Option<ShadowApproval>,
        /// Internal detail for the caller's UI, excluded from tool results.
        diagnostic: Option<String>,
    },
    Deny(AuthorityDenial),
}

/// Implementations are trusted clients of the runtime. They decide the
/// exact proposed call, and recheck current authority for any human approval.
pub trait RuntimeAuthority: Send + Sync {
    fn preflight_turn(&self, context: &TurnContext) -> Result<(), AuthorityDenial>;
    fn authorize_tool(&self, context: &TurnContext, call: &ToolCall) -> AuthorityDecision;

    fn authorize_approved_tool(
        &self,
        _context: &TurnContext,
        _call: &ToolCall,
    ) -> AuthorityDecision {
        AuthorityDecision::Deny(AuthorityDenial {
            authority: AuthorityLayer::YanaControlPlane,
            reason: "no human approval authority is available".into(),
            diagnostic: None,
        })
    }
}

pub(super) fn narrow_by_intent(
    context: &TurnContext,
    call: &ToolCall,
    decision: AuthorityDecision,
) -> AuthorityDecision {
    let (Some(intent), AuthorityDecision::Allow { capability, .. }) = (&context.intent, &decision)
    else {
        return decision;
    };
    let declared = intent.declared_capabilities.contains(capability);
    let in_scope = intent.declared_scope.is_empty()
        || (capability == "command.execute"
            && command_text(call).is_some_and(|command| {
                intent
                    .declared_scope
                    .iter()
                    .any(|entry| crate::capability::lease::command_matches(entry, &command))
            }));
    if declared && in_scope {
        decision
    } else {
        AuthorityDecision::HumanApprovalRequired {
            authority: AuthorityLayer::YanaControlPlane,
            reason: "the call is outside the declared intent".into(),
            shadow: None,
            diagnostic: None,
        }
    }
}

pub(super) fn command_text(call: &ToolCall) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Args {
        command: String,
    }
    serde_json::from_str::<Args>(&call.arguments_json)
        .ok()
        .map(|args| args.command)
}
