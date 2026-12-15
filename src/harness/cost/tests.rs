use super::*;
use std::fs;
use tempfile::TempDir;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn skill(name: &str, description: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n---\nbody\n")
}

fn category_of<'a>(report: &'a Report, start: &str) -> &'a Category {
    report
        .categories
        .iter()
        .find(|c| c.name.starts_with(start))
        .unwrap()
}

fn sample() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        ".claude/skills/alpha/SKILL.md",
        &skill("alpha", "does the first thing"),
    );
    write(
        root,
        ".claude/skills/beta/SKILL.md",
        &skill("beta", "does the second thing"),
    );
    // The same skill under core/ is a mirror that Claude Code does not load.
    write(
        root,
        "core/skills/alpha/SKILL.md",
        &skill("alpha", "does the first thing"),
    );
    write(
        root,
        ".claude/agents/helper.md",
        "---\nname: helper\ndescription: helps\n---\nbody\n",
    );
    write(root, "CLAUDE.md", &"c".repeat(350));
    write(root, ".claude/rules/one.md", &"r".repeat(70));
    write(root, ".claude/rules/nested/two.md", &"r".repeat(35));
    write(
        root,
        ".claude/commands/go.md",
        "---\ndescription: run it\n---\nbody\n",
    );
    dir
}

#[test]
fn estimate_rounds_up_and_is_zero_for_nothing() {
    assert_eq!(estimate_tokens(0), 0);
    assert_eq!(estimate_tokens(7), 2);
    assert_eq!(estimate_tokens(350), 100);
    assert_eq!(estimate_tokens(351), 101);
}

#[test]
fn counts_each_category_and_ignores_the_core_mirror() {
    let dir = sample();
    let report = measure(dir.path());
    assert_eq!(
        category_of(&report, "skills").count,
        2,
        "the core/ copy must not be counted"
    );
    assert_eq!(category_of(&report, "agents").count, 1);
    assert_eq!(
        category_of(&report, "rules").count,
        2,
        "nested rule files are loaded too"
    );
    assert_eq!(category_of(&report, "slash commands").count, 1);
}

#[test]
fn whole_files_count_all_their_characters() {
    let dir = sample();
    let report = measure(dir.path());
    let instructions = category_of(&report, "CLAUDE.md");
    assert_eq!(
        (instructions.count, instructions.chars, instructions.tokens),
        (1, 350, 100)
    );
    assert_eq!(category_of(&report, "rules").chars, 105);
}

#[test]
fn listed_items_count_name_description_and_overhead_only() {
    let dir = sample();
    let report = measure(dir.path());
    let expected = ("alpha".len() + "does the first thing".len() + LISTING_OVERHEAD_CHARS)
        + ("beta".len() + "does the second thing".len() + LISTING_OVERHEAD_CHARS);
    assert_eq!(
        category_of(&report, "skills").chars,
        expected,
        "the body of a skill is not in the listing"
    );
}

#[test]
fn total_is_the_sum_and_largest_is_sorted() {
    let dir = sample();
    let report = measure(dir.path());
    assert_eq!(
        report.total_tokens,
        report.categories.iter().map(|c| c.tokens).sum::<usize>()
    );
    assert!(report.largest.windows(2).all(|w| w[0].chars >= w[1].chars));
    assert_eq!(report.largest[0].path, "CLAUDE.md");
}

#[test]
fn an_empty_project_costs_nothing_and_does_not_fail() {
    let dir = tempfile::tempdir().unwrap();
    let report = measure(dir.path());
    assert_eq!(report.total_tokens, 0);
    assert!(report.categories.iter().all(|c| c.count == 0));
}

#[test]
fn characters_are_counted_not_bytes() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "CLAUDE.md", &"đ".repeat(35));
    let report = measure(dir.path());
    assert_eq!(category_of(&report, "CLAUDE.md").chars, 35);
    assert_eq!(category_of(&report, "CLAUDE.md").tokens, 10);
}

#[test]
fn the_report_serialises_with_a_schema_version() {
    let dir = sample();
    let json = serde_json::to_value(measure(dir.path())).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert!(json["categories"].is_array() && json["largest"].is_array());
}
