//! Local-first research ledger.
//!
//! A research entry is a claim with an inspectable source and the day it was
//! observed. This records evidence; it deliberately does not fetch pages,
//! summarize a source, or turn a URL into a truth claim.

use chrono::Utc;
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

use freshness::{cmd_assess, cmd_audit};
use listing::{cmd_brief, cmd_list, cmd_show};
use probe::cmd_probe;

mod freshness;
mod listing;
mod probe;

#[derive(Subcommand)]
pub enum ResearchAction {
    /// Save a claim with a URL that a human or agent can inspect later
    Add {
        claim: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, default_value = "medium")]
        confidence: String,
        #[arg(long)]
        tag: Vec<String>,
    },
    /// List evidence records, optionally narrowed by lexical query
    List {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Show a single source-backed claim
    Show { id: String },
    /// Produce a bounded evidence brief; does not synthesize unsupported conclusions
    Brief {
        question: String,
        #[arg(long, default_value_t = 8)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Assess whether matching records are fresh enough to support a review
    Assess {
        question: String,
        #[arg(long, default_value_t = 30)]
        max_age_days: i64,
        #[arg(long, default_value_t = 8)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Flag source-backed claims whose observation date is older than the threshold
    Audit {
        #[arg(long, default_value_t = 30)]
        max_age_days: i64,
        #[arg(long)]
        json: bool,
    },
    /// Check whether a source URL responds; never changes claim freshness or content
    Probe { id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResearchRecord {
    pub id: String,
    pub claim: String,
    pub source: String,
    pub title: Option<String>,
    pub confidence: String,
    pub tags: Vec<String>,
    pub observed_at: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ResearchStore {
    #[serde(default)]
    records: Vec<ResearchRecord>,
}

fn path() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".yana-ai")
        .join("research.json")
}

fn load() -> Result<ResearchStore, String> {
    let file = path();
    if !file.exists() {
        return Ok(ResearchStore::default());
    }
    serde_json::from_str(&fs::read_to_string(file).map_err(|e| e.to_string())?)
        .map_err(|e| format!("research ledger is invalid JSON: {e}"))
}

fn save(store: &ResearchStore) -> Result<(), String> {
    let file = path();
    let parent = file.parent().expect("research path has parent");
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = file.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::rename(tmp, file).map_err(|e| e.to_string())
}

fn valid_source(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    matches!(scheme, "https" | "http")
        && !rest.is_empty()
        && !rest.starts_with('/')
        && !rest.chars().any(char::is_whitespace)
}

fn is_safe_to_persist(value: &str) -> bool {
    matches!(
        crate::route::classify_sensitivity(value).0,
        crate::route::Sensitivity::Public | crate::route::Sensitivity::Internal
    )
}

fn query_terms(value: &str) -> Vec<String> {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| term.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect()
}

pub fn rank(records: &[ResearchRecord], query: &str, limit: usize) -> Vec<ResearchRecord> {
    let terms = query_terms(query);
    let mut ranked: Vec<(usize, &ResearchRecord)> = records
        .iter()
        .filter_map(|record| {
            let haystack = format!(
                "{} {} {} {}",
                record.claim,
                record.source,
                record.title.as_deref().unwrap_or(""),
                record.tags.join(" ")
            )
            .to_lowercase();
            let score = terms
                .iter()
                .filter(|term| haystack.contains(term.as_str()))
                .count();
            (score > 0).then_some((score, record))
        })
        .collect();
    ranked.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| right.observed_at.cmp(&left.observed_at))
            .then_with(|| left.id.cmp(&right.id))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, item)| item.clone())
        .collect()
}

pub fn dispatch(action: ResearchAction) {
    let result = match action {
        ResearchAction::Add {
            claim,
            source,
            title,
            confidence,
            tag,
        } => cmd_add(claim, source, title, confidence, tag),
        ResearchAction::List { query, json } => cmd_list(query.as_deref(), json),
        ResearchAction::Show { id } => cmd_show(&id),
        ResearchAction::Brief {
            question,
            limit,
            json,
        } => cmd_brief(&question, limit, json),
        ResearchAction::Assess {
            question,
            max_age_days,
            limit,
            json,
        } => cmd_assess(&question, max_age_days, limit, json),
        ResearchAction::Audit { max_age_days, json } => cmd_audit(max_age_days, json),
        ResearchAction::Probe { id } => cmd_probe(&id),
    };
    if let Err(error) = result {
        eprintln!("yana-rt research: {error}");
        std::process::exit(2);
    }
}

fn cmd_add(
    claim: String,
    source: String,
    title: Option<String>,
    confidence: String,
    tags: Vec<String>,
) -> Result<(), String> {
    if claim.trim().is_empty() {
        return Err("claim cannot be empty".into());
    }
    if !valid_source(&source) {
        return Err("source must be an http(s) URL without whitespace".into());
    }
    if !is_safe_to_persist(&format!(
        "{claim} {source} {}",
        title.as_deref().unwrap_or("")
    )) {
        return Err("refusing to persist confidential or sovereign research content".into());
    }
    let mut store = load()?;
    let record = ResearchRecord {
        id: Uuid::new_v4().to_string(),
        claim,
        source,
        title,
        confidence,
        tags,
        observed_at: Utc::now().format("%Y-%m-%d").to_string(),
    };
    store.records.push(record.clone());
    save(&store)?;
    println!(
        "stored research:{}\n  observed: {}\n  source: {}",
        &record.id[..8],
        record.observed_at,
        record.source
    );
    Ok(())
}

#[cfg(test)]
mod tests;
