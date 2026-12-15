//! `harness trim`: which skills could leave the always-loaded listing, and what that would save.
//!
//! It only reads. It looks at the skills under `.claude/skills/` (the ones Claude Code lists at
//! the start of a session) and reports three things it can measure:
//! - skills that share a name (only one of them can be the one that is meant);
//! - skills the audit marks as errors (for example, ones that still use a removed API);
//! - the skills with the longest listing text.
//!
//! It does NOT say which skills are unused: there is no usage data here, so that choice stays
//! with a person. The savings are estimates from `harness cost` (characters / 3.5).

use super::audit::{self, Severity};
use super::cost::{estimate_tokens, listing_chars};
use super::inventory::{self, Entry, Kind};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

const LOADED_ROOT: &str = ".claude";
const HEAVIEST_SHOWN: usize = 10;
const SKILLS_PREFIX: &str = ".claude/skills/";

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct Candidate {
    pub path: String,
    pub tokens: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct DuplicateGroup {
    pub name: String,
    pub items: Vec<Candidate>,
    /// Saving if the most expensive copy is the one kept.
    pub saving_min: usize,
    /// Saving if the cheapest copy is the one kept.
    pub saving_max: usize,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub skills: usize,
    pub listing_tokens: usize,
    pub duplicates: Vec<DuplicateGroup>,
    pub duplicates_saving_min: usize,
    pub duplicates_saving_max: usize,
    pub broken: Vec<Candidate>,
    pub broken_saving: usize,
    pub heaviest: Vec<Candidate>,
    pub note: &'static str,
}

fn skill_name(entry: &Entry) -> String {
    entry
        .frontmatter
        .name
        .clone()
        .or_else(|| entry.dir_name.clone())
        .unwrap_or_default()
}

fn tokens_of(entry: &Entry) -> usize {
    let description = entry.frontmatter.description.as_deref().unwrap_or("");
    estimate_tokens(listing_chars(&skill_name(entry), description))
}

fn candidate(entry: &Entry) -> Candidate {
    Candidate {
        path: entry.path.clone(),
        tokens: tokens_of(entry),
    }
}

fn duplicate_groups(skills: &[&Entry]) -> Vec<DuplicateGroup> {
    let mut by_name: BTreeMap<String, Vec<&Entry>> = BTreeMap::new();
    for entry in skills {
        by_name.entry(skill_name(entry)).or_default().push(entry);
    }
    let mut groups = Vec::new();
    for (name, mut entries) in by_name {
        if name.is_empty() || entries.len() < 2 {
            continue;
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let items: Vec<Candidate> = entries.iter().map(|e| candidate(e)).collect();
        let total: usize = items.iter().map(|c| c.tokens).sum();
        let cheapest = items.iter().map(|c| c.tokens).min().unwrap_or(0);
        let dearest = items.iter().map(|c| c.tokens).max().unwrap_or(0);
        groups.push(DuplicateGroup {
            name,
            items,
            saving_min: total - dearest,
            saving_max: total - cheapest,
        });
    }
    groups.sort_by(|a, b| b.saving_max.cmp(&a.saving_max).then(a.name.cmp(&b.name)));
    groups
}

fn broken_skills(inv: &inventory::Inventory, skills: &[&Entry]) -> Vec<Candidate> {
    let report = audit::run(inv);
    let mut paths: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error && f.path.starts_with(SKILLS_PREFIX))
        .map(|f| f.path.as_str())
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths
        .into_iter()
        .filter_map(|p| skills.iter().find(|e| e.path == p).map(|e| candidate(e)))
        .collect()
}

pub fn analyse(root: &Path) -> Report {
    let inv = inventory::scan(root);
    let skills: Vec<&Entry> = inv
        .entries
        .iter()
        .filter(|e| e.kind == Kind::Skill && e.root == LOADED_ROOT)
        .collect();
    let duplicates = duplicate_groups(&skills);
    let broken = broken_skills(&inv, &skills);
    let mut heaviest: Vec<Candidate> = skills.iter().map(|e| candidate(e)).collect();
    heaviest.sort_by(|a, b| b.tokens.cmp(&a.tokens).then(a.path.cmp(&b.path)));
    let listing_tokens = heaviest.iter().map(|c| c.tokens).sum();
    heaviest.truncate(HEAVIEST_SHOWN);
    Report {
        schema_version: 1,
        skills: skills.len(),
        listing_tokens,
        duplicates_saving_min: duplicates.iter().map(|g| g.saving_min).sum(),
        duplicates_saving_max: duplicates.iter().map(|g| g.saving_max).sum(),
        duplicates,
        broken_saving: broken.iter().map(|c| c.tokens).sum(),
        broken,
        heaviest,
        note: "Estimates (characters / 3.5). The groups can overlap. This does not say which skills are unused: that needs usage data and a person's decision.",
    }
}

pub fn print_human(report: &Report, groups_shown: usize) {
    println!(
        "{} skills listed, about {} tokens\n",
        report.skills, report.listing_tokens
    );
    println!(
        "same name defined more than once: {} groups, would save {} to {} tokens",
        report.duplicates.len(),
        report.duplicates_saving_min,
        report.duplicates_saving_max
    );
    for g in report.duplicates.iter().take(groups_shown) {
        let paths: Vec<&str> = g.items.iter().map(|c| c.path.as_str()).collect();
        println!(
            "  {:<28} {} tokens at most  {}",
            g.name,
            g.saving_max,
            paths.join("  |  ")
        );
    }
    println!(
        "\nskills the audit marks as errors: {}, would save {} tokens",
        report.broken.len(),
        report.broken_saving
    );
    for c in report.broken.iter().take(groups_shown) {
        println!("  {:>5} tokens  {}", c.tokens, c.path);
    }
    println!("\nlongest listing text:");
    for c in &report.heaviest {
        println!("  {:>5} tokens  {}", c.tokens, c.path);
    }
    println!("\n{}", report.note);
}

#[cfg(test)]
mod tests;
