//! What the runtime has to know in a chat: whether work is stopped, which capability a tool is,
//! and whether the person in front of it said yes to exactly this call.
//!
//! A yes is kept in memory only, and only while the client holds the `Answer`. It counts for one
//! call of one turn, and only as long as the call would still do what the person was shown: the
//! preview is worked out again, and a file or a search address that changed since makes it void.

use super::approval_preview;
use super::tools::is_plan_mode_tool;
use crate::capability::registry::{ApprovalRequirement, Manifest};
use crate::model::tool::ToolCall;
use crate::runtime::{
    AuthorityEnvironment, HaltStatus, HaltStore, RegisteredCapability, TurnContext,
};
use anyhow::Result;
use serde_json::Value;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub struct ChatEnvironment {
    halts: HaltStore,
    manifest: Manifest,
    plan_mode: bool,
    person_present: bool,
    approved: Mutex<Option<Approved>>,
}

struct Approved {
    context: TurnContext,
    call: ToolCall,
    shown: Value,
}

/// While this is held, the call it was given for counts as approved.
#[must_use = "the approval ends when this is dropped"]
pub struct Answer<'a>(&'a ChatEnvironment);

impl ChatEnvironment {
    /// `person_present` only for a client that knows that someone is at it, such as a terminal
    /// chat: answers a person asked to remember are used only then.
    pub fn new(halts: HaltStore, person_present: bool) -> Self {
        Self {
            halts,
            manifest: Manifest::all(),
            plan_mode: false,
            person_present,
            approved: Mutex::new(None),
        }
    }

    /// In plan mode nothing that changes something exists, not even with a person's approval.
    pub fn in_plan_mode(mut self, on: bool) -> Self {
        self.plan_mode = on;
        self
    }

    /// The person said yes to `call` after seeing `shown`, the value `approval_preview::for_call`
    /// gave. One call at a time.
    pub fn approve(
        &self,
        context: &TurnContext,
        call: &ToolCall,
        shown: Value,
    ) -> Result<Answer<'_>, String> {
        if !context.human_initiated {
            return Err("only a person's own turn can be approved here".into());
        }
        if shown.get("error").is_some() {
            return Err("a call that could not be shown cannot be approved".into());
        }
        let mut approved = self.approved();
        if approved.is_some() {
            return Err("another call is being approved".into());
        }
        *approved = Some(Approved {
            context: context.clone(),
            call: call.clone(),
            shown,
        });
        Ok(Answer(self))
    }

    /// A panic elsewhere leaves a whole value behind: it is only ever replaced.
    fn approved(&self) -> MutexGuard<'_, Option<Approved>> {
        self.approved.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Answer<'_> {
    fn drop(&mut self) {
        *self.0.approved() = None;
    }
}

impl AuthorityEnvironment for ChatEnvironment {
    fn halt_status(&self, root: &Path) -> Result<HaltStatus> {
        self.halts.status(root)
    }

    fn capability(
        &self,
        context: &TurnContext,
        call: &ToolCall,
    ) -> Result<Option<RegisteredCapability>> {
        if self.plan_mode && !is_plan_mode_tool(&call.name) {
            return Ok(None);
        }
        let found = self
            .manifest
            .get_by_tool_name(&call.name)
            .filter(|found| (found.availability)(&context.session.repo_root));
        Ok(found.map(|found| RegisteredCapability {
            name: found.name.into(),
            requires_human_approval: found.approval == ApprovalRequirement::HumanApprovalPerCall,
        }))
    }

    fn confirmed_approval(&self, context: &TurnContext, call: &ToolCall) -> Result<bool> {
        let approved = self.approved();
        let Some(approved) = approved.as_ref() else {
            return Ok(false);
        };
        if approved.context != *context || approved.call != *call {
            return Ok(false);
        }
        let root = &context.session.repo_root;
        let now = approval_preview::for_call(root, &call.name, &call.arguments_json);
        Ok(now.as_ref() == Some(&approved.shown))
    }

    fn person_present(&self, _root: &Path) -> Result<bool> {
        Ok(self.person_present)
    }

    /// The preview names the address and the query, and `confirmed_approval` compares it.
    fn disclosure_is_shown(&self, call: &ToolCall) -> bool {
        call.name == "web_search"
    }
}

#[cfg(all(test, unix))]
mod tests;
