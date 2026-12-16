use super::{load, rank, ResearchRecord};
use chrono::Utc;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct AssessedResearchRecord {
    record: ResearchRecord,
    age_days: i64,
    freshness: &'static str,
    confidence_recognized: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ResearchAssessment {
    question: String,
    max_age_days: i64,
    verdict: &'static str,
    caveat: &'static str,
    records: Vec<AssessedResearchRecord>,
}

fn recognized_confidence(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "low" | "medium" | "high"
    )
}

fn assess_records(
    records: &[ResearchRecord],
    today: chrono::NaiveDate,
    max_age_days: i64,
) -> Vec<AssessedResearchRecord> {
    records
        .iter()
        .map(|record| {
            let age_days = chrono::NaiveDate::parse_from_str(&record.observed_at, "%Y-%m-%d")
                .map(|observed| (today - observed).num_days())
                .unwrap_or(i64::MAX);
            let confidence_recognized = recognized_confidence(&record.confidence);
            let freshness = if age_days > max_age_days {
                "stale"
            } else if !confidence_recognized {
                "unrated"
            } else {
                "fresh"
            };
            AssessedResearchRecord {
                record: record.clone(),
                age_days,
                freshness,
                confidence_recognized,
            }
        })
        .collect()
}

fn assessment_verdict(records: &[AssessedResearchRecord]) -> &'static str {
    if records.is_empty() || !records.iter().any(|record| record.freshness == "fresh") {
        "insufficient-fresh-evidence"
    } else if records.iter().any(|record| record.freshness != "fresh") {
        "needs-review"
    } else {
        "ready-for-review"
    }
}

pub(super) fn cmd_assess(
    question: &str,
    max_age_days: i64,
    limit: usize,
    json: bool,
) -> Result<(), String> {
    if max_age_days < 0 {
        return Err("max-age-days must be non-negative".into());
    }
    let ranked = rank(&load()?.records, question, limit);
    let records = assess_records(&ranked, Utc::now().date_naive(), max_age_days);
    let assessment = ResearchAssessment {
        question: question.into(),
        max_age_days,
        verdict: assessment_verdict(&records),
        caveat: "Fresh source-backed records support review only; they do not establish that a claim is true.",
        records,
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&assessment).map_err(|error| error.to_string())?
        );
        return Ok(());
    }
    println!(
        "Evidence assessment for: {}\nVerdict: {}",
        assessment.question, assessment.verdict
    );
    if assessment.records.is_empty() {
        println!("No matching source-backed records.");
    }
    for item in assessment.records {
        println!(
            "- {} · {} days · {}\n  Source: {}",
            item.freshness, item.age_days, item.record.claim, item.record.source
        );
    }
    println!("Caveat: {}", assessment.caveat);
    Ok(())
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ResearchAuditItem {
    record: ResearchRecord,
    age_days: i64,
}

fn stale_records(
    records: &[ResearchRecord],
    today: chrono::NaiveDate,
    max_age_days: i64,
) -> Vec<ResearchAuditItem> {
    records
        .iter()
        .filter_map(|record| {
            let observed =
                chrono::NaiveDate::parse_from_str(&record.observed_at, "%Y-%m-%d").ok()?;
            let age_days = (today - observed).num_days();
            (age_days > max_age_days).then(|| ResearchAuditItem {
                record: record.clone(),
                age_days,
            })
        })
        .collect()
}

pub(super) fn cmd_audit(max_age_days: i64, json: bool) -> Result<(), String> {
    if max_age_days < 0 {
        return Err("max-age-days must be non-negative".into());
    }
    let today = Utc::now().date_naive();
    let stale = stale_records(&load()?.records, today, max_age_days);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"today": today, "max_age_days": max_age_days, "stale": stale})
            )
            .map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!("Research freshness audit — older than {max_age_days} days");
    if stale.is_empty() {
        println!("No stale records. This is freshness only, not a validation of the claims.");
    }
    for item in stale {
        println!(
            "- {} days · {}\n  Source: {}",
            item.age_days, item.record.claim, item.record.source
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
