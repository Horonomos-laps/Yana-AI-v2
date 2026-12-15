use super::*;
use std::fs;
use tempfile::TempDir;

fn write_skill(root: &Path, dir: &str, name: &str, description: &str, body: &str) {
    let path = root.join(".claude/skills").join(dir).join("SKILL.md");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!("---\nname: {name}\ndescription: {description}\n---\n{body}\n"),
    )
    .unwrap();
}

fn sample() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_skill(root, "review", "review", "short", "body");
    write_skill(
        root,
        "vendor--review",
        "review",
        &"a much longer description ".repeat(10),
        "body",
    );
    write_skill(root, "plain", "plain", "unique skill", "body");
    write_skill(
        root,
        "old-teams",
        "old-teams",
        "builds a team",
        "call TeamCreate to start",
    );
    dir
}

#[test]
fn skills_that_share_a_name_are_grouped_with_a_saving_range() {
    let report = analyse(sample().path());
    assert_eq!(report.duplicates.len(), 1);
    let group = &report.duplicates[0];
    assert_eq!(group.name, "review");
    assert_eq!(group.items.len(), 2);
    let tokens: Vec<usize> = group.items.iter().map(|c| c.tokens).collect();
    let (low, high) = (*tokens.iter().min().unwrap(), *tokens.iter().max().unwrap());
    assert_eq!(
        group.saving_max, high,
        "keeping the cheapest saves the dearest one"
    );
    assert_eq!(
        group.saving_min, low,
        "keeping the dearest saves the cheapest one"
    );
    assert!(group.saving_min < group.saving_max);
}

#[test]
fn a_skill_with_a_unique_name_is_not_a_duplicate() {
    let report = analyse(sample().path());
    assert!(report.duplicates.iter().all(|g| g.name != "plain"));
}

#[test]
fn a_skill_the_audit_marks_as_an_error_is_listed_as_broken() {
    let report = analyse(sample().path());
    let paths: Vec<&str> = report.broken.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, [".claude/skills/old-teams/SKILL.md"]);
    assert_eq!(report.broken_saving, report.broken[0].tokens);
}

#[test]
fn the_heaviest_list_is_sorted_and_capped() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..15 {
        write_skill(
            dir.path(),
            &format!("s{i}"),
            &format!("s{i}"),
            &"x".repeat(10 * (i + 1)),
            "b",
        );
    }
    let report = analyse(dir.path());
    assert_eq!(report.heaviest.len(), HEAVIEST_SHOWN);
    assert!(report
        .heaviest
        .windows(2)
        .all(|w| w[0].tokens >= w[1].tokens));
    assert_eq!(report.skills, 15);
}

#[test]
fn the_core_mirror_is_ignored() {
    let dir = sample();
    let mirror = dir.path().join("core/skills/review/SKILL.md");
    fs::create_dir_all(mirror.parent().unwrap()).unwrap();
    fs::write(
        &mirror,
        "---\nname: review\ndescription: mirror\n---\nbody\n",
    )
    .unwrap();
    assert_eq!(
        analyse(dir.path()).duplicates.len(),
        1,
        "core/ is not loaded, so it is not counted"
    );
}

#[test]
fn an_empty_project_reports_nothing_and_does_not_fail() {
    let dir = tempfile::tempdir().unwrap();
    let report = analyse(dir.path());
    assert_eq!((report.skills, report.listing_tokens), (0, 0));
    assert!(report.duplicates.is_empty() && report.broken.is_empty() && report.heaviest.is_empty());
}

#[test]
fn the_total_is_at_least_every_saving_and_the_report_is_json() {
    let report = analyse(sample().path());
    assert!(report.listing_tokens >= report.duplicates_saving_max);
    assert!(report.listing_tokens >= report.broken_saving);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert!(json["note"].as_str().unwrap().contains("usage data"));
}
