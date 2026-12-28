use super::*;
use crate::runtime::receipt::verify::{
    verify_log, verify_workspace, CheckpointComparison, LogKind, VerifyOptions, VerifyReport,
};

impl Fixture {
    fn run_tool(&self) {
        let decision = self.decide().unwrap();
        let ticket = self
            .store
            .start(decision, &self.call, DateTime::UNIX_EPOCH)
            .unwrap();
        self.store
            .finish(ticket, None, DateTime::UNIX_EPOCH)
            .unwrap();
    }

    fn options(&self) -> VerifyOptions {
        VerifyOptions {
            state_dir: self.store.state.clone(),
            public_keys: vec![self.store.signer.public_key()],
            strict: true,
        }
    }

    fn verify(&self) -> VerifyReport {
        verify_workspace(self.root.path(), &self.options()).unwrap()
    }

    fn lines(&self, name: &str) -> Vec<String> {
        let text = fs::read_to_string(self.log(name)).unwrap();
        text.lines().map(str::to_string).collect()
    }

    fn write(&self, name: &str, lines: &[String]) {
        fs::write(self.log(name), format!("{}\n", lines.join("\n"))).unwrap();
    }
}

#[test]
fn whole_logs_are_verified_and_checking_changes_no_file() {
    let f = Fixture::new();
    assert!(f.verify().is_verified(true), "no log yet");
    assert!(!f.log(DECISIONS).parent().unwrap().exists());
    f.run_tool();
    f.run_tool();
    let before = (f.lines(DECISIONS), f.lines(EXECUTIONS));
    let report = f.verify();
    assert!(report.is_verified(true), "{report:?}");
    assert_eq!(
        (report.decisions.verified, report.executions.verified),
        (2, 4)
    );
    assert_eq!(report.executions.head.seq, Some(3));
    assert_eq!(before, (f.lines(DECISIONS), f.lines(EXECUTIONS)));
}

#[test]
fn an_edited_removed_or_swapped_record_is_named_by_its_line() {
    let f = Fixture::new();
    for _ in 0..4 {
        f.decide().unwrap();
    }
    let lines = f.lines(DECISIONS);
    let mut edited = lines.clone();
    edited[1] = edited[1].replace("file.read", "file.write");
    let mut removed = lines.clone();
    removed.remove(1);
    let mut swapped = lines.clone();
    swapped.swap(1, 2);
    for damaged in [edited, removed, swapped] {
        f.write(DECISIONS, &damaged);
        let report = f.verify().decisions;
        assert_eq!(report.broken.as_ref().unwrap().line, 2);
        assert_eq!(report.verified, 1);
        assert!(!report.is_verified(false));
    }
}

#[test]
fn a_cut_off_end_shows_against_the_saved_head() {
    let f = Fixture::new();
    for _ in 0..3 {
        f.decide().unwrap();
    }
    let lines = f.lines(DECISIONS);
    f.write(DECISIONS, &lines[..1]);
    let report = f.verify().decisions;
    assert!(report.broken.is_none());
    assert!(matches!(
        report.checkpoint,
        CheckpointComparison::Mismatch { .. }
    ));
    assert!(!report.is_verified(false));
    fs::remove_file(f.log(DECISIONS)).unwrap();
    assert!(!f.verify().decisions.is_verified(false), "a deleted log");

    let mut elsewhere = f.options();
    let empty = tempfile::tempdir().unwrap();
    elsewhere.state_dir = empty.path().to_owned();
    f.write(DECISIONS, &lines);
    let report = verify_log(f.root.path(), LogKind::Decisions, &elsewhere).unwrap();
    assert_eq!(report.report.checkpoint, CheckpointComparison::Missing);
    assert!(report.report.is_verified(false));
    assert!(!report.report.is_verified(true));
}

#[test]
fn unsigned_and_interrupted_records_are_never_called_verified() {
    let f = Fixture::new();
    f.decide().unwrap();
    let mut old: AuthorityDecisionReceipt = serde_json::from_str(&f.lines(DECISIONS)[0]).unwrap();
    (old.seq, old.prev_hash, old.key_id, old.sig) = (None, None, None, None);
    let legacy = Fixture::new();
    fs::create_dir(legacy.log(DECISIONS).parent().unwrap()).unwrap();
    legacy.write(DECISIONS, &[serde_json::to_string(&old).unwrap()]);
    legacy.decide().unwrap();
    let report = legacy.verify().decisions;
    assert_eq!((report.legacy, report.verified), (1, 1));
    assert!(report.broken.is_none() && !report.is_verified(false));

    let whole = fs::read_to_string(f.log(DECISIONS)).unwrap();
    fs::write(f.log(DECISIONS), format!("{whole}{{\"half")).unwrap();
    let report = f.verify().decisions;
    assert!(!report.interruptions[0].recovered && !report.is_verified(false));
    f.decide().unwrap();
    let report = f.verify().decisions;
    assert_eq!(report.verified, 2);
    assert!(report.interruptions[0].recovered && !report.is_verified(false));
    assert_eq!(report.interruptions[0].evidence_bytes, "{\"half".len());
}

#[test]
fn a_record_signed_by_another_key_is_not_trusted() {
    let f = Fixture::new();
    f.decide().unwrap();
    let mut options = f.options();
    options.public_keys.clear();
    let report = verify_workspace(f.root.path(), &options).unwrap();
    let detail = report.decisions.broken.as_ref().unwrap().detail.clone();
    assert!(detail.contains("untrusted receipt key"), "{detail}");
    assert!(!report.is_verified(false));
}

#[test]
fn a_run_without_its_decision_or_its_end_is_reported() {
    let f = Fixture::new();
    let decision = f.decide().unwrap();
    f.store
        .start(decision, &f.call, DateTime::UNIX_EPOCH)
        .unwrap();
    let codes = |report: VerifyReport| -> Vec<&str> {
        assert!(!report.is_verified(false));
        report.problems.iter().map(|problem| problem.code).collect()
    };
    assert_eq!(codes(f.verify()), ["execution_incomplete"]);
    fs::remove_file(f.log(DECISIONS)).unwrap();
    assert_eq!(
        codes(f.verify()),
        ["execution_decision_missing", "execution_incomplete"]
    );
}

#[test]
fn a_log_behind_a_link_is_refused() {
    let f = Fixture::new();
    f.decide().unwrap();
    let log = f.log(DECISIONS);
    let moved = f.root.path().join("moved");
    fs::rename(&log, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &log).unwrap();
    assert!(verify_workspace(f.root.path(), &f.options()).is_err());
}
