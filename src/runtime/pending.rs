//! A turn that waits for a person's answer longer than the program runs.
//!
//! The original kept this in the project, where whoever can change the project could also write
//! an answer. Here it is in the person's private directory. An answer is given once, counts for
//! a limited time and is used once. It allows nothing by itself: the call goes through the same
//! checks as any approved call when the turn goes on.
//!
//! A record holds the conversation, which can contain secrets: it is private, and it is removed
//! when it is used. It never holds a key.

use super::checkpoint::sync_dir;
use super::private_file::{check_name, read, record_outside, write_new};
use super::TurnContext;
use crate::capability::config_trust;
use crate::evidence::signing;
use crate::model::provider::ChatMessage;
use crate::model::tool::ToolCall;
use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MAX_RECORD_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ANSWER_BYTES: u64 = 4096;
/// Longer than a person is likely to remember what they were asked.
pub const MAX_WAIT: Duration = Duration::hours(24);

/// What the turn needs to go on, and what the person decides on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PausedTurn {
    pub context: TurnContext,
    pub provider: String,
    pub model: String,
    pub system: Option<String>,
    /// Up to and including the call that waits.
    pub messages: Vec<ChatMessage>,
    pub tool_rounds: usize,
    pub call: ToolCall,
    /// The preview of the call. An approval counts only while the call would still do this.
    pub shown: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingApproval {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub turn: PausedTurn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalAnswer {
    pub allow: bool,
    pub by: String,
    pub at: DateTime<Utc>,
}

pub struct PendingStore {
    directory: PathBuf,
}

impl PendingStore {
    pub fn for_user() -> Result<Self> {
        Self::in_trust_store(&config_trust::store_dir()?)
    }

    /// Trusted clients may supply an alternate private trust directory.
    pub fn in_trust_store(trust: &Path) -> Result<Self> {
        ensure!(trust.is_absolute(), "trust directory must be absolute");
        Ok(Self {
            directory: trust.join("pending"),
        })
    }

    pub fn save(
        &self,
        turn: PausedTurn,
        wait: Duration,
        now: DateTime<Utc>,
    ) -> Result<PendingApproval> {
        ensure!(
            turn.context.human_initiated,
            "only a person's own turn waits for a person"
        );
        ensure!(
            turn.shown.is_object() && turn.shown.get("error").is_none(),
            "a call that could not be shown cannot wait for an approval"
        );
        ensure!(
            wait > Duration::zero() && wait <= MAX_WAIT,
            "a question waits at most {} hours",
            MAX_WAIT.num_hours()
        );
        let folder = self.folder(&turn.context.session.repo_root)?;
        signing::ensure_dir(&folder)?;
        let approval = PendingApproval {
            id: signing::random_id_hex()?,
            created_at: now,
            expires_at: now + wait,
            turn,
        };
        let bytes = serde_json::to_vec(&approval)?;
        ensure!(
            bytes.len() as u64 <= MAX_RECORD_BYTES,
            "the conversation is too large to be put aside"
        );
        write_new(&question(&folder, &approval.id), &bytes).context("cannot save the question")?;
        sync_dir(&folder)?;
        Ok(approval)
    }

    pub fn get(&self, root: &Path, id: &str) -> Result<PendingApproval> {
        check_id(id)?;
        self.load(root, &question(&self.folder(root)?, id), id)
    }

    /// Those that wait for an answer at `now`, the oldest first, and how many could not be read.
    pub fn waiting(
        &self,
        root: &Path,
        now: DateTime<Utc>,
    ) -> Result<(Vec<PendingApproval>, usize)> {
        let folder = self.folder(root)?;
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok((Vec::new(), 0)),
            Err(error) => return Err(error).context("cannot list the questions"),
        };
        let (mut waiting, mut unreadable) = (Vec::new(), 0);
        for entry in entries {
            let name = entry?.file_name();
            let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            if answer(&folder, id).exists() {
                continue;
            }
            match self.get(root, id) {
                Ok(approval) if approval.expires_at > now => waiting.push(approval),
                Ok(_) => {}
                Err(_) => unreadable += 1,
            }
        }
        waiting.sort_by_key(|approval| approval.created_at);
        Ok((waiting, unreadable))
    }

    /// Records what a person decided. Only the first answer counts, also between programs.
    pub fn answer(
        &self,
        root: &Path,
        id: &str,
        allow: bool,
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<()> {
        check_name(by)?;
        let approval = self.get(root, id)?;
        ensure!(approval.expires_at > now, "the question has expired");
        let folder = self.folder(root)?;
        let bytes = serde_json::to_vec(&ApprovalAnswer {
            allow,
            by: by.into(),
            at: now,
        })?;
        // Written aside and then given its name: it is there whole or not at all.
        let aside = folder.join(format!(".{}.tmp", signing::random_id_hex()?));
        write_new(&aside, &bytes).context("cannot save the answer")?;
        let placed = fs::hard_link(&aside, answer(&folder, id));
        let cleaned = fs::remove_file(&aside);
        match placed {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                bail!("the question was answered already")
            }
            placed => placed.context("cannot save the answer")?,
        }
        cleaned.context("cannot remove a temporary file")?;
        sync_dir(&folder)
    }

    /// The question and its answer, for the turn to go on. Works once: the record is gone after.
    /// `None` while there is no answer.
    pub fn take(
        &self,
        root: &Path,
        id: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<(PendingApproval, ApprovalAnswer)>> {
        check_id(id)?;
        let folder = self.folder(root)?;
        let answer = answer(&folder, id);
        let Some(bytes) = read(&answer, MAX_ANSWER_BYTES)? else {
            self.get(root, id)?;
            return Ok(None);
        };
        let given: ApprovalAnswer =
            serde_json::from_slice(&bytes).context("the answer is damaged")?;
        // Whoever gets to rename it is the one that goes on.
        let taken = folder.join(format!("{id}.taken"));
        match fs::rename(question(&folder, id), &taken) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                bail!("there is no such question, or it was used already")
            }
            renamed => renamed.context("cannot use the answer")?,
        }
        let approval = self.load(root, &taken, id);
        for path in [&taken, &answer] {
            fs::remove_file(path).context("cannot remove a used question")?;
        }
        let approval = approval?;
        ensure!(approval.expires_at > now, "the question has expired");
        Ok(Some((approval, given)))
    }

    /// Removes the questions that expired, with their conversations. Also one that was
    /// left when the program ended while it was being used.
    pub fn remove_expired(&self, root: &Path, now: DateTime<Utc>) -> Result<usize> {
        let folder = self.folder(root)?;
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error).context("cannot list the questions"),
        };
        let mut removed = 0;
        for entry in entries {
            let name = entry?.file_name();
            let Some(id) = name.to_str().and_then(|name| {
                name.strip_suffix(".json")
                    .or_else(|| name.strip_suffix(".taken"))
            }) else {
                continue;
            };
            let path = folder.join(&name);
            if !self
                .load(root, &path, id)
                .is_ok_and(|found| found.expires_at <= now)
            {
                continue;
            }
            for path in [path, answer(&folder, id)] {
                match fs::remove_file(path) {
                    Err(error) if error.kind() != ErrorKind::NotFound => {
                        return Err(error).context("cannot remove an expired question")
                    }
                    _ => {}
                }
            }
            removed += 1;
        }
        Ok(removed)
    }

    fn load(&self, root: &Path, path: &Path, id: &str) -> Result<PendingApproval> {
        let bytes = read(path, MAX_RECORD_BYTES)?.context("there is no such question")?;
        let approval: PendingApproval =
            serde_json::from_slice(&bytes).context("the question is damaged")?;
        let same_root =
            approval.turn.context.session.repo_root.canonicalize()? == root.canonicalize()?;
        ensure!(
            approval.id == id && same_root,
            "the question belongs to something else"
        );
        Ok(approval)
    }

    fn folder(&self, root: &Path) -> Result<PathBuf> {
        record_outside(&self.directory, root, "approvals")
    }
}

/// It can come from a command line: it must not lead anywhere else.
fn check_id(id: &str) -> Result<()> {
    let plain = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    ensure!(plain, "not the id of a question");
    Ok(())
}

fn question(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.json"))
}

fn answer(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.answer"))
}

#[cfg(test)]
mod tests;
