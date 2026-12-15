//! `harness cost`: a rough estimate of the tokens a project puts in front of the model before
//! any work starts.
//!
//! What Claude Code loads at the start of a session, as far as this repository has measured it:
//! - every skill: its name and description (the listing the model sees);
//! - every agent: its name and description;
//! - the project's `CLAUDE.md` and `AGENTS.md`, in full;
//! - every file under `.claude/rules/`, in full (the folder is loaded as a whole);
//! - every slash command under `.claude/commands/`: its name and description.
//!
//! Only `.claude/` is counted for skills and agents. The `core/` copies are not loaded by Claude
//! Code, so counting them would double the number.
//!
//! The figure is an estimate: characters divided by 3.5. It is not the model's own tokenizer, so
//! treat it as good to within roughly 30 percent, and use it to compare a project with itself.

use super::inventory::{self, Kind};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

/// Characters per token used for the estimate.
const CHARS_PER_TOKEN: f64 = 3.5;
/// Fixed overhead of one listed item: bullet, separator and the like.
const LISTING_OVERHEAD_CHARS: usize = 6;
const LOADED_ROOT: &str = ".claude";

#[derive(Debug, Serialize, PartialEq, Clone)]
pub struct Item {
    pub path: String,
    pub chars: usize,
    pub tokens: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Category {
    pub name: &'static str,
    pub count: usize,
    pub chars: usize,
    pub tokens: usize,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub chars_per_token: f64,
    pub categories: Vec<Category>,
    pub total_tokens: usize,
    pub largest: Vec<Item>,
}

pub fn estimate_tokens(chars: usize) -> usize {
    (chars as f64 / CHARS_PER_TOKEN).ceil() as usize
}

pub(super) fn listing_chars(name: &str, description: &str) -> usize {
    name.chars().count() + description.chars().count() + LISTING_OVERHEAD_CHARS
}

fn item(path: &str, chars: usize) -> Item {
    Item {
        path: path.to_string(),
        chars,
        tokens: estimate_tokens(chars),
    }
}

fn category(name: &'static str, items: &[Item]) -> Category {
    let chars = items.iter().map(|i| i.chars).sum();
    Category {
        name,
        count: items.len(),
        chars,
        tokens: estimate_tokens(chars),
    }
}

fn markdown_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            found.extend(markdown_files(&path));
        } else if path.extension().is_some_and(|e| e == "md") {
            found.push(path);
        }
    }
    found.sort();
    found
}

fn whole_files(root: &Path, files: &[PathBuf]) -> Vec<Item> {
    files
        .iter()
        .filter_map(|p| {
            let text = fs::read_to_string(p).ok()?;
            let rel = p
                .strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            Some(item(&rel, text.chars().count()))
        })
        .collect()
}

fn listed_commands(root: &Path) -> Vec<Item> {
    let dir = root.join(".claude/commands");
    markdown_files(&dir)
        .iter()
        .filter_map(|p| {
            let text = fs::read_to_string(p).ok()?;
            let fm = inventory::parse_frontmatter(&text);
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            let rel = p
                .strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            Some(item(
                &rel,
                listing_chars(&stem, fm.description.as_deref().unwrap_or("")),
            ))
        })
        .collect()
}

pub fn measure(root: &Path) -> Report {
    let inv = inventory::scan(root);
    let listed = |kind: Kind| -> Vec<Item> {
        inv.entries
            .iter()
            .filter(|e| e.kind == kind && e.root == LOADED_ROOT)
            .map(|e| {
                let name = e
                    .frontmatter
                    .name
                    .as_deref()
                    .or(e.dir_name.as_deref())
                    .unwrap_or("");
                item(
                    &e.path,
                    listing_chars(name, e.frontmatter.description.as_deref().unwrap_or("")),
                )
            })
            .collect()
    };
    let (skills, agents) = (listed(Kind::Skill), listed(Kind::Agent));
    let instructions = whole_files(root, &[root.join("CLAUDE.md"), root.join("AGENTS.md")]);
    let rules = whole_files(root, &markdown_files(&root.join(".claude/rules")));
    let commands = listed_commands(root);
    let categories = vec![
        category("skills (name and description)", &skills),
        category("agents (name and description)", &agents),
        category("CLAUDE.md and AGENTS.md", &instructions),
        category("rules (.claude/rules, loaded in full)", &rules),
        category("slash commands (name and description)", &commands),
    ];
    let mut largest: Vec<Item> = [skills, agents, instructions, rules, commands].concat();
    largest.sort_by(|a, b| b.chars.cmp(&a.chars).then_with(|| a.path.cmp(&b.path)));
    Report {
        schema_version: 1,
        chars_per_token: CHARS_PER_TOKEN,
        total_tokens: categories.iter().map(|c| c.tokens).sum(),
        categories,
        largest,
    }
}

pub fn print_human(report: &Report, top: usize) {
    println!(
        "estimated tokens loaded before any work starts (chars / {}):\n",
        report.chars_per_token
    );
    for c in &report.categories {
        println!("  {:>9} tokens  {:>6} items  {}", c.tokens, c.count, c.name);
    }
    println!("  {:>9} tokens  total", report.total_tokens);
    println!("\nlargest single items:");
    for i in report.largest.iter().take(top) {
        println!("  {:>7} tokens  {}", i.tokens, i.path);
    }
    println!("\nThis is an estimate, not the model's tokenizer: use it to compare a project with itself.");
}

#[cfg(test)]
mod tests;
