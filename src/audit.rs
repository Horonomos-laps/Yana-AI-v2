//! Hash-chained audit log: one JSON line per tool call, each line carrying the hash
//! of the line before it, so deleting or editing any line breaks every hash after it.
//!
//! The record layout and hash rule are the ones the original Yana AI hook wrote
//! (`core/hooks/audit-log.sh`), so logs written there still verify here:
//! `hash = sha256("ts|hook|tool|agent|input|decision|prev_hash")`, and the first
//! entry points at `sha256("YANA_GENESIS")`.

use anyhow::{Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const GENESIS_SEED: &str = "YANA_GENESIS";
const INPUT_MAX_CHARS: usize = 300;
const REDACTED: &str = "[REDACTED]";
// Same ceiling the shell hook used (50 tries x 20 ms): past it the entry is written unlocked.
const LOCK_WAIT: Duration = Duration::from_secs(1);
const LOCK_POLL: Duration = Duration::from_millis(20);
const SECRET_WORDS: &str = r"(?i)(SECRET|TOKEN|PASSWORD|API_KEY|PRIVATE_KEY|BEARER)";
const SECRET_FILES: &str = r"\.(env|pem|key|secret|cred)";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Entry {
    pub ts: String,
    pub hook: String,
    pub tool: String,
    pub agent: String,
    pub input: String,
    pub decision: String,
    pub prev_hash: String,
    pub hash: String,
    #[serde(default)]
    pub degraded: bool,
}

/// What a caller supplies; the timestamp and the hashes are filled in by `append`.
pub struct NewEntry<'a> {
    pub hook: &'a str,
    pub tool: &'a str,
    pub agent: &'a str,
    pub input: &'a str,
    pub decision: &'a str,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Intact { entries: usize },
    Broken { line: usize, reason: String },
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn genesis_hash() -> String {
    sha256_hex(GENESIS_SEED)
}

fn entry_hash(e: &Entry, prev: &str) -> String {
    sha256_hex(&format!(
        "{}|{}|{}|{}|{}|{}|{}",
        e.ts, e.hook, e.tool, e.agent, e.input, e.decision, prev
    ))
}

/// Compact the tool input, cut it to 300 characters and hide it if it may hold a secret.
pub fn mask_input(tool_input: &Value) -> String {
    let compact: String = tool_input
        .to_string()
        .chars()
        .take(INPUT_MAX_CHARS)
        .collect();
    let path = tool_input
        .get("file_path")
        .or_else(|| tool_input.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let secret_file = Regex::new(SECRET_FILES)
        .map(|re| re.is_match(path))
        .unwrap_or(true);
    let secret_text = Regex::new(SECRET_WORDS)
        .map(|re| re.is_match(&compact))
        .unwrap_or(true);
    if secret_file || secret_text {
        REDACTED.to_string()
    } else {
        compact
    }
}

fn last_hash(log: &Path) -> String {
    let text = fs::read_to_string(log).unwrap_or_default();
    text.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| serde_json::from_str::<Entry>(l).ok())
        .map(|e| e.hash)
        .filter(|h| !h.is_empty())
        .unwrap_or_else(genesis_hash)
}

#[cfg(unix)]
fn lock_exclusive(file: &fs::File) -> bool {
    use std::os::unix::io::AsRawFd;
    let start = Instant::now();
    loop {
        // SAFETY: the descriptor belongs to `file`, which outlives this call.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return true;
        }
        if start.elapsed() >= LOCK_WAIT {
            return false;
        }
        std::thread::sleep(LOCK_POLL);
    }
}

#[cfg(not(unix))]
fn lock_exclusive(_file: &fs::File) -> bool {
    false
}

/// Add one entry to the log. Takes a lock on `<log>.lock` so that parallel tool calls
/// cannot read the same previous hash; if the lock is not won within a second the entry
/// is still written and marked `degraded`.
pub fn append(log: &Path, new: &NewEntry) -> Result<Entry> {
    if let Some(dir) = log.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let lock_path = PathBuf::from(format!("{}.lock", log.display()));
    let lock_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .with_context(|| format!("opening {}", lock_path.display()))?;
    let held = lock_exclusive(&lock_file);
    let prev = last_hash(log);
    let mut entry = Entry {
        ts: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        hook: new.hook.into(),
        tool: new.tool.into(),
        agent: new.agent.into(),
        input: new.input.into(),
        decision: new.decision.into(),
        prev_hash: prev.clone(),
        hash: String::new(),
        degraded: !held,
    };
    entry.hash = entry_hash(&entry, &prev);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .with_context(|| format!("opening {}", log.display()))?;
    writeln!(file, "{}", serde_json::to_string(&entry)?)?;
    Ok(entry)
}

/// Walk the log from the top and report the first line that does not match its own hash
/// or does not point at the hash of the line before it.
pub fn verify(log: &Path) -> Result<Verdict> {
    let text = fs::read_to_string(log).with_context(|| format!("reading {}", log.display()))?;
    let mut prev = genesis_hash();
    let mut count = 0;
    for (index, line) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let line_no = index + 1;
        let Ok(entry) = serde_json::from_str::<Entry>(line) else {
            return Ok(Verdict::Broken {
                line: line_no,
                reason: "not a valid entry".into(),
            });
        };
        if entry.prev_hash != prev {
            return Ok(Verdict::Broken {
                line: line_no,
                reason: "prev_hash does not match the line before".into(),
            });
        }
        if entry.hash != entry_hash(&entry, &entry.prev_hash) {
            return Ok(Verdict::Broken {
                line: line_no,
                reason: "hash does not match the content".into(),
            });
        }
        prev = entry.hash;
        count += 1;
    }
    Ok(Verdict::Intact { entries: count })
}

fn default_log() -> PathBuf {
    let root = std::env::var_os("CLAUDE_PROJECT_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    root.join(".claude/state/audit-chain.log")
}

/// PostToolUse hook. Best effort: it never blocks a tool call, so every failure ends in exit 0.
pub fn cmd_audit_log() -> i32 {
    let mut raw = String::new();
    if std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw).is_err() {
        return 0;
    }
    let event: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let text = |key: &str, default: &str| {
        event
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string()
    };
    let input = mask_input(event.get("tool_input").unwrap_or(&Value::Null));
    let new = NewEntry {
        hook: "audit-log",
        tool: &text("tool_name", ""),
        agent: &text("agent_name", "manual"),
        input: &input,
        decision: "allow",
    };
    if let Err(error) = append(&default_log(), &new) {
        eprintln!("[audit-log] could not write the entry: {error:#}");
    }
    0
}

/// Exit 0 intact, 1 broken, 2 log missing or unreadable (the codes the original policy defined).
pub fn cmd_audit_verify(log: Option<PathBuf>) -> i32 {
    let path = log.unwrap_or_else(default_log);
    match verify(&path) {
        Ok(Verdict::Intact { entries }) => {
            println!("audit chain intact: {entries} entries");
            0
        }
        Ok(Verdict::Broken { line, reason }) => {
            eprintln!("audit chain BROKEN at line {line}: {reason}");
            1
        }
        Err(error) => {
            eprintln!("audit log unreadable: {error:#}");
            2
        }
    }
}

#[cfg(test)]
mod tests;
