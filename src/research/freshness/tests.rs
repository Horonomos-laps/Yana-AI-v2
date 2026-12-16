use super::*;
use crate::research::tests::record;

#[test]
fn audit_only_flags_records_older_than_threshold() {
    let records = vec![
        ResearchRecord {
            observed_at: "2026-07-01".into(),
            ..record("old", "Old model release", "https://old.test", &[])
        },
        ResearchRecord {
            observed_at: "2026-08-25".into(),
            ..record("recent", "Recent note", "https://recent.test", &[])
        },
    ];
    let today = chrono::NaiveDate::from_ymd_opt(2026, 8, 27).unwrap();
    let stale = stale_records(&records, today, 10);
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].record.id, "old");
}

#[test]
fn assessment_requires_at_least_one_fresh_rated_record() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 8, 27).unwrap();
    let stale = ResearchRecord {
        observed_at: "2026-07-01".into(),
        ..record(
            "old",
            "GLM pricing changed",
            "https://example.com/pricing",
            &["glm"],
        )
    };
    let unrated = ResearchRecord {
        confidence: "reported".into(),
        ..record(
            "new",
            "GLM pricing changed",
            "https://example.com/pricing",
            &["glm"],
        )
    };
    let assessed = assess_records(&[stale, unrated], today, 30);
    assert_eq!(
        assessed
            .iter()
            .map(|item| item.freshness)
            .collect::<Vec<_>>(),
        vec!["stale", "unrated"]
    );
    assert_eq!(assessment_verdict(&assessed), "insufficient-fresh-evidence");
}

#[test]
fn assessment_marks_mixed_freshness_for_review() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 8, 27).unwrap();
    let fresh = record(
        "fresh",
        "Rust support",
        "https://example.com/rust",
        &["rust"],
    );
    let stale = ResearchRecord {
        observed_at: "2026-07-01".into(),
        ..record("old", "Rust support", "https://example.com/rust", &["rust"])
    };
    let assessed = assess_records(&[fresh, stale], today, 30);
    assert_eq!(assessment_verdict(&assessed), "needs-review");
}
