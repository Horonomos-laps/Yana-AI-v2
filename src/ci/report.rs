use super::CiFinding;

pub(super) fn print_report(target: &str, status: &str, findings: &[CiFinding]) {
    println!("\n  Yana AI CI Health Check");
    println!("  Target: {target}\n");
    println!("  Status: {status}\n");
    if findings.is_empty() {
        println!("  ✓ All CI checks passed\n");
        return;
    }
    for finding in findings {
        println!("  [{}] {}", finding.id, finding.message);
        println!("       Fix: {}\n", finding.fix);
    }
    let fail = findings
        .iter()
        .filter(|finding| finding.level == "FAIL")
        .count();
    let warn = findings
        .iter()
        .filter(|finding| finding.level == "WARN")
        .count();
    let info = findings
        .iter()
        .filter(|finding| finding.level == "INFO")
        .count();
    println!("  Summary: {fail} fail · {warn} warn · {info} info\n");
}
