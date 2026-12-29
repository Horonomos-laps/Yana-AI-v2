use crate::capability::lease::LeaseStore;
use crate::model::tool::ToolCall;
use crate::runtime::TurnContext;
use anyhow::Result;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HaltStatus {
    Clear,
    Active,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredCapability {
    pub name: String,
    pub requires_human_approval: bool,
}

/// Trusted code implements these checks. No context field or model argument
/// can attest to HALT, capability availability, isolation or human approval.
pub trait AuthorityEnvironment: Send + Sync {
    fn halt_status(&self, root: &Path) -> Result<HaltStatus>;
    fn capability(
        &self,
        context: &TurnContext,
        call: &ToolCall,
    ) -> Result<Option<RegisteredCapability>>;

    /// Verify the person's decision against this turn and exact tool payload.
    fn confirmed_approval(&self, _context: &TurnContext, _call: &ToolCall) -> Result<bool> {
        Ok(false)
    }

    /// True only when, for this kind of call, the person is shown where it sends data and
    /// `confirmed_approval` holds the approval to exactly that. Without it, a call that sends
    /// data out is refused.
    fn disclosure_is_shown(&self, _call: &ToolCall) -> bool {
        false
    }

    /// True only when the app can establish that the person is present.
    fn person_present(&self, _root: &Path) -> Result<bool> {
        Ok(false)
    }

    fn commands_are_isolated(&self) -> bool {
        false
    }

    /// Only supply a lease store if grants in it can be trusted. A raw lease
    /// file in an untrusted workspace is not proof of a grant.
    fn delegated_lease_store(&self, _root: &Path) -> Result<Option<LeaseStore>> {
        Ok(None)
    }
}
