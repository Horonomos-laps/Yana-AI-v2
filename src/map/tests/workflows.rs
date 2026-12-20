use super::{dir, scan_workflows, wf, WfPermissions};

fn wf_risk(body: &str) -> WfPermissions {
    let (d, t) = dir();
    wf(&d, "w.yml", body);
    scan_workflows(&t).remove(0)
}

// ── workflow permissions ─────────────────────────────────────────────────────

#[test]
fn workflow_risk_scales_with_write_permissions_and_secrets() {
    let none = wf_risk("name: a\non: push\njobs: {}\n");
    assert_eq!(
        (none.risk.as_str(), none.has_secrets, none.write_perms.len()),
        ("LOW", false, 0)
    );
    assert_eq!(wf_risk("permissions:\n  contents: write\n").risk, "MEDIUM");
    assert_eq!(
        wf_risk("permissions:\n  contents: write\n  packages: write\n").risk,
        "HIGH"
    );
    let secrets = wf_risk("env:\n  T: ${{ secrets.TOKEN }}\n");
    assert_eq!(
        (secrets.risk.as_str(), secrets.has_secrets),
        ("MEDIUM", true)
    );
}

#[test]
fn only_yml_and_yaml_files_are_scanned_and_a_missing_directory_is_empty() {
    let (d, t) = dir();
    assert!(scan_workflows(&t).is_empty());
    wf(&d, "a.yml", "x: 1\n");
    wf(&d, "b.yaml", "x: 1\n");
    wf(&d, "c.txt", "contents: write\n");
    let mut names: Vec<String> = scan_workflows(&t).into_iter().map(|w| w.file).collect();
    names.sort();
    assert_eq!(names, vec!["a.yml", "b.yaml"]);
}

#[test]
fn write_all_is_high_risk() {
    let w = wf_risk("name: x\non: push\npermissions: write-all\njobs:\n  a:\n    runs-on: x\n");
    assert_eq!(w.risk, "HIGH");
    assert!(w.write_perms.iter().any(|p| p == "write-all"));
}

#[test]
fn commented_out_permissions_are_not_counted() {
    let w =
        wf_risk("name: y\n# permissions:\n#   contents: write\n#   packages: write\njobs: {}\n");
    assert!(w.write_perms.is_empty());
    assert_eq!(w.risk, "LOW");
    let inline = wf_risk("name: y\npermissions: {}\n# contents: write # old\n");
    assert!(inline.write_perms.is_empty());
}

#[test]
fn a_trailing_comment_and_a_commented_secret_are_not_counted() {
    let trailing = wf_risk("name: z\npermissions: {} # was contents: write\njobs: {}\n");
    assert!(trailing.write_perms.is_empty());
    assert_eq!(trailing.risk, "LOW");
    let secret = wf_risk("name: z\n# T: ${{ secrets.TOKEN }}\njobs: {}\n");
    assert!(!secret.has_secrets);
    assert_eq!(secret.risk, "LOW");
}
