//! Remember a person's answer as an exact lease in their private store.

use super::decision::command_text;
use super::level_rules::{dangerous_command, is_opaque_command};
use super::{AuthorityEnvironment, TurnContext};
use crate::capability::command::tokenize_command;
use crate::capability::lease::{Lease, LeaseStore, HUMAN_GRANT_SUBJECT_PREFIX};
use crate::capability::program_path::is_bare_name;
use crate::guard::same_name::folded;
use crate::model::tool::ToolCall;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::path::Path;

pub const SESSION_GRANT_MINUTES: u64 = 8 * 60;
pub const ALWAYS_GRANT_MINUTES: u64 = 90 * 24 * 60;
const WORKSPACE_SUBJECT: &str = "human-grant:workspace";
pub(super) const GRANTABLE_CAPABILITY: &str = "command.execute";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalScope {
    #[default]
    Once,
    Session,
    Always,
}

const NEVER_REMEMBER_PROGRAMS: &[&str] = &["csh", "tcsh", "su"];
const PROJECT_CODE_RUNNERS: &[&str] = &[
    "cargo",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "make",
    "cmake",
    "gradle",
    "mvn",
    "go",
    "pytest",
    "just",
    "swift",
    "xcodebuild",
];

pub fn project_code_warning(call: &ToolCall) -> Option<&'static str> {
    let command = command_text(call)?;
    let argv = tokenize_command(&command).ok()?;
    let program = Path::new(argv.first()?).file_name()?.to_str()?;
    PROJECT_CODE_RUNNERS.contains(&folded(program).as_str()).then_some(
        "this command runs code from the project folder; later edits to it will run without asking again",
    )
}

fn session_subject(session_id: &str) -> String {
    format!("{HUMAN_GRANT_SUBJECT_PREFIX}session:{session_id}")
}

fn usable_session(session: &str) -> bool {
    !session.trim().is_empty() && !session.chars().any(char::is_control)
}

fn rememberable_command(command: &str) -> Result<()> {
    let argv = tokenize_command(command)?;
    let program = argv.first().context("the command has no program")?;
    ensure!(
        program.is_ascii() && is_bare_name(program),
        "remembering a command requires a bare ASCII program name"
    );
    ensure!(
        dangerous_command(command).is_none()
            && !is_opaque_command(command)
            && !NEVER_REMEMBER_PROGRAMS.contains(&folded(program).as_str()),
        "this command requires approval each time"
    );
    Ok(())
}

/// Store a longer-lived answer after a trusted client verified that the
/// person approved this same call. A refusal to remember leaves the live
/// approval decision to authority.
pub fn grant_for_decision(
    environment: &dyn AuthorityEnvironment,
    context: &TurnContext,
    call: &ToolCall,
    decided_by: &str,
    scope: ApprovalScope,
) -> Result<Option<Lease>> {
    if scope == ApprovalScope::Once {
        return Ok(None);
    }
    ensure!(
        context.human_initiated && usable_session(&context.session.session_id),
        "only a person's own identifiable session can remember an answer"
    );
    ensure!(
        !decided_by.trim().is_empty() && !decided_by.chars().any(char::is_control),
        "the approval requires a person's name"
    );
    let root = &context.session.repo_root;
    ensure!(
        environment.halt_status(root)? == super::HaltStatus::Clear,
        "HALT is active or unavailable"
    );
    let capability = environment
        .capability(context, call)?
        .context("the capability is unavailable")?;
    ensure!(
        capability.name == GRANTABLE_CAPABILITY && environment.confirmed_approval(context, call)?,
        "only a verified command approval can be remembered"
    );
    let command = command_text(call).context("the call has no valid command to remember")?;
    rememberable_command(&command)?;

    let store = LeaseStore::for_human_grants(root)?;
    let (subject, minutes) = match scope {
        ApprovalScope::Once => return Ok(None),
        ApprovalScope::Session => (
            session_subject(&context.session.session_id),
            SESSION_GRANT_MINUTES,
        ),
        ApprovalScope::Always => (WORKSPACE_SUBJECT.into(), ALWAYS_GRANT_MINUTES),
    };
    grant_exact(&store, &subject, &command, decided_by, minutes).map(Some)
}

fn grant_exact(
    store: &LeaseStore,
    subject: &str,
    command: &str,
    decided_by: &str,
    minutes: u64,
) -> Result<Lease> {
    // Surface read errors even though find_live_exact treats them as a miss.
    store.list()?;
    if let Some(existing) = store.find_live_exact(subject, GRANTABLE_CAPABILITY, command) {
        return Ok(existing);
    }
    store.grant_exact(subject, GRANTABLE_CAPABILITY, command, decided_by, minutes)
}

pub(super) fn matching_human_grant(
    root: &Path,
    session: &str,
    command: &str,
) -> Result<Option<String>> {
    if !usable_session(session) || rememberable_command(command).is_err() {
        return Ok(None);
    }
    let store = LeaseStore::for_human_grants(root)?;
    // Using one needs the project's lock, which not every project is set up for.
    if store.list()?.is_empty() {
        return Ok(None);
    }
    consume(&store, root, session, command)
}

fn consume(
    store: &LeaseStore,
    root: &Path,
    session: &str,
    command: &str,
) -> Result<Option<String>> {
    for subject in [session_subject(session), WORKSPACE_SUBJECT.into()] {
        if let Some(id) =
            store.try_consume_matching(&subject, GRANTABLE_CAPABILITY, root, Some(command))?
        {
            ensure!(
                store
                    .find_live_exact(&subject, GRANTABLE_CAPABILITY, command)
                    .is_some_and(|exact| exact.id == id),
                "matched a lease other than the exact remembered answer"
            );
            return Ok(Some(id));
        }
    }
    Ok(None)
}

#[cfg(all(test, unix))]
mod tests;
