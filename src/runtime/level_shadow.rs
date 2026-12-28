//! Levels above Remember only record what they would have allowed.

use super::level::{verdict, CallFacts, ControlLevel, LevelVerdict};
use super::receipt::log_file;
use crate::evidence::signing;
use crate::filelock;
use anyhow::{ensure, Result};
use chrono::{DateTime, Utc};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

pub const MAX_ENFORCED_LEVEL: ControlLevel = ControlLevel::Remember;
const SHADOW_LOG: &str = "level-shadow.jsonl";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShadowApproval {
    level: ControlLevel,
    capability: String,
    subject: String,
}

impl ShadowApproval {
    pub(super) fn for_call(level: ControlLevel, facts: &CallFacts<'_>) -> Option<Self> {
        if level <= MAX_ENFORCED_LEVEL || verdict(level, facts) != LevelVerdict::Allow {
            return None;
        }
        let subject = facts.command.or(facts.path).unwrap_or("");
        Some(Self {
            level,
            capability: facts.capability.into(),
            subject: signing::sha256_hex(subject.as_bytes())[..16].to_string(),
        })
    }

    pub(super) fn record(&self, root: &Path, decision_id: &str, now: DateTime<Utc>) -> Result<()> {
        let root = root.canonicalize()?;
        let mut file = log_file::open(&root, SHADOW_LOG)?;
        ensure!(
            filelock::lock_exclusive(&file, Duration::ZERO),
            "could not lock level shadow log"
        );
        log_file::check_visible(&file, &root.join(".yana-ai").join(SHADOW_LOG))?;
        let line = serde_json::json!({
            "ts": now.to_rfc3339(),
            "level": self.level.number(),
            "capability": self.capability,
            "would": "allow",
            "decision_id": decision_id,
            "subject": self.subject,
        });
        let mut bytes = serde_json::to_vec(&line)?;
        bytes.push(b'\n');
        file.write_all(&bytes)?;
        Ok(())
    }
}
