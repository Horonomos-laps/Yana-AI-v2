//! Reading, locking and atomically writing a project's `.claude/settings.json`.

use crate::filelock;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const IGNORE_LINES: [&str; 3] = [
    ".claude/settings.json.yana-backup",
    ".claude/settings.json.*.yana-tmp",
    ".claude/state/",
];

const SETTINGS: &str = ".claude/settings.json";
const LOCK_FILE: &str = ".claude/state/guard-installer.lock";
const LOCK_WAIT: Duration = Duration::from_secs(10);

pub fn settings_path(project: &Path) -> PathBuf {
    project.join(SETTINGS)
}

fn shape_ok(settings: &Value) -> bool {
    let Some(hooks) = settings.get("hooks") else {
        return true;
    };
    let Some(events) = hooks.as_object() else {
        return false;
    };
    events.values().all(|groups| {
        groups.as_array().is_some_and(|gs| {
            gs.iter().all(|g| {
                g.is_object()
                    && g.get("hooks").is_none_or(|hs| {
                        hs.as_array()
                            .is_some_and(|a| a.iter().all(Value::is_object))
                    })
            })
        })
    })
}

/// Read settings.json. Missing or blank means `{}`; anything unreadable is an error.
pub fn load(path: &Path) -> Result<Value> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => bail!(
            "{} could not be read ({e}). It was left unchanged.",
            path.display()
        ),
    };
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    let value: Value = serde_json::from_str(&text).map_err(|e| {
        anyhow::anyhow!(
            "{} could not be read as JSON ({e}). Fix it or move it aside. It was left unchanged.",
            path.display()
        )
    })?;
    if !value.is_object() || !shape_ok(&value) {
        bail!(
            "{} must hold a JSON object with hooks as {{event: [{{hooks: [...]}}]}}. Fix it or move it aside. It was left unchanged.",
            path.display()
        );
    }
    Ok(value)
}

/// Write settings.json atomically: same directory temp file, original mode kept, symlink
/// followed, one backup of the first version.
pub fn save(path: &Path, value: &Value) -> Result<()> {
    let dir = path.parent().context("settings path has no parent")?;
    fs::create_dir_all(dir)?;
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let existed = real.exists();
    if existed {
        let backup = PathBuf::from(format!("{}.yana-backup", path.display()));
        if !backup.exists() {
            fs::copy(&real, &backup).with_context(|| format!("backing up {}", real.display()))?;
        }
    }
    let name = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = real.with_file_name(format!("{name}.{}.yana-tmp", std::process::id()));
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    let result = fs::write(&temp, text).and_then(|_| {
        if existed {
            fs::set_permissions(&temp, fs::metadata(&real)?.permissions())?;
        }
        fs::rename(&temp, &real)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("writing {}", real.display()))
}

/// Add the lines that keep the backup, temp and state files out of git.
pub fn ensure_ignored(project: &Path) -> Result<()> {
    let path = project.join(".gitignore");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let present: Vec<&str> = existing.lines().collect();
    let missing: Vec<&str> = IGNORE_LINES
        .iter()
        .copied()
        .filter(|l| !present.contains(l))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let prefix = if existing.is_empty() || existing.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    fs::write(&path, format!("{existing}{prefix}{}\n", missing.join("\n")))?;
    Ok(())
}

/// Hold the installer lock for the whole read, change and write.
pub fn with_lock<T>(project: &Path, action: impl FnOnce() -> Result<T>) -> Result<T> {
    let path = project.join(LOCK_FILE);
    fs::create_dir_all(path.parent().context("lock path has no parent")?)?;
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&path)?;
    if !filelock::lock_exclusive(&file, LOCK_WAIT) && cfg!(unix) {
        bail!(
            "another install is running (lock {} was busy for {}s)",
            path.display(),
            LOCK_WAIT.as_secs()
        );
    }
    action()
}
