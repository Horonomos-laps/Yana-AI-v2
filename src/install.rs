//! Register `yana-guard` as hooks in a project's `.claude/settings.json`, and remove it again.
//!
//! The rules come from the lessons of the installer this replaces:
//! - a settings file that cannot be read is never treated as empty (the next save would wipe
//!   the user's permissions and env), the install stops and the file is left as it was;
//! - the file is replaced atomically, keeps its mode, is rewritten through a symlink, and is
//!   backed up once;
//! - hooks the user wrote are never touched; only commands that run `yana-guard` are managed;
//! - two installs at once cannot lose each other's changes.

use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

mod file;
mod hooks;

pub use file::*;
pub use hooks::*;

/// Register the default hooks. With `dry_run` nothing is written and the result is returned.
pub fn install(project: &Path, binary: &Path, dry_run: bool) -> Result<Value> {
    with_lock(project, || {
        let path = settings_path(project);
        let mut settings = load(&path)?;
        for spec in &DEFAULT_HOOKS {
            register(&mut settings, spec, binary);
        }
        if !dry_run {
            ensure_ignored(project)?;
            save(&path, &settings)?;
        }
        Ok(settings)
    })
}

/// Remove every managed hook, leaving the user's own.
pub fn uninstall(project: &Path) -> Result<usize> {
    with_lock(project, || {
        let path = settings_path(project);
        if !path.exists() {
            return Ok(0);
        }
        let mut settings = load(&path)?;
        let removed = DEFAULT_HOOKS
            .iter()
            .filter(|s| detach(&mut settings, s.subcommand).is_some())
            .count();
        if removed > 0 {
            save(&path, &settings)?;
        }
        Ok(removed)
    })
}

fn resolve_binary(binary: Option<PathBuf>) -> Result<PathBuf> {
    let path = match binary {
        Some(p) => p,
        None => std::env::current_exe().context("cannot find the running yana-guard binary")?,
    };
    let real =
        fs::canonicalize(&path).with_context(|| format!("{} does not exist", path.display()))?;
    if !real.is_file() {
        bail!("{} is not a file", real.display());
    }
    Ok(real)
}

fn project_or_cwd(project: Option<PathBuf>) -> PathBuf {
    project
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
}

fn report(error: &anyhow::Error) -> i32 {
    eprintln!("Error: {error:#}");
    2
}

pub fn cmd_install(project: Option<PathBuf>, binary: Option<PathBuf>, dry_run: bool) -> i32 {
    let project = project_or_cwd(project);
    let outcome = resolve_binary(binary).and_then(|b| install(&project, &b, dry_run));
    match outcome {
        Ok(settings) if dry_run => {
            println!(
                "{}",
                serde_json::to_string_pretty(&settings["hooks"]).unwrap_or_default()
            );
            0
        }
        Ok(_) => {
            println!(
                "Registered {} yana-guard hooks in {}",
                DEFAULT_HOOKS.len(),
                settings_path(&project).display()
            );
            0
        }
        Err(e) => report(&e),
    }
}

pub fn cmd_uninstall(project: Option<PathBuf>) -> i32 {
    match uninstall(&project_or_cwd(project)) {
        Ok(n) => {
            println!("Removed {n} yana-guard hooks");
            0
        }
        Err(e) => report(&e),
    }
}

pub fn cmd_status(project: Option<PathBuf>, binary: Option<PathBuf>) -> i32 {
    let project = project_or_cwd(project);
    let outcome =
        resolve_binary(binary).and_then(|b| load(&settings_path(&project)).map(|s| (s, b)));
    match outcome {
        Ok((settings, binary)) => {
            for spec in &DEFAULT_HOOKS {
                println!(
                    "{:12} {:8} {:?}",
                    spec.subcommand,
                    spec.event,
                    state_of(&settings, spec, &binary)
                );
            }
            0
        }
        Err(e) => report(&e),
    }
}

#[cfg(test)]
mod tests;
