//! Levels above Remember only record what they would have allowed.

use super::level::{verdict, CallFacts, ControlLevel, LevelVerdict};
use super::receipt::log_file;
use crate::evidence::signing;
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::io::Write;
use std::path::Path;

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
        log_file::lock(&file, "level shadow log")?;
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

#[cfg(all(test, unix))]
#[test]
fn a_shadow_writer_waits_for_the_open_log() {
    use crate::filelock;
    use std::time::Duration;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let shadow = ShadowApproval::for_call(
        ControlLevel::Sandboxed,
        &CallFacts {
            capability: "command.execute",
            command: Some("cargo test"),
            path: None,
            root: &root,
            sandboxed: true,
        },
    )
    .unwrap();
    let held = log_file::open(&root, SHADOW_LOG).unwrap();
    assert!(filelock::lock_exclusive(&held, Duration::ZERO));
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            barrier.wait();
            shadow.record(&root, "decision", DateTime::UNIX_EPOCH)
        });
        barrier.wait();
        std::thread::sleep(Duration::from_millis(100));
        drop(held);
        writer.join().unwrap().unwrap();
    });
}
