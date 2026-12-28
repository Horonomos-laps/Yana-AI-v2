use super::*;
use crate::runtime::checkpoint::{Checkpoint, Head};

#[test]
fn concurrent_writers_open_the_log_independently_and_do_not_fork_it() {
    const WRITERS: usize = 6;
    const WRITES: usize = 5;
    let f = Fixture::new();
    let barrier = std::sync::Barrier::new(WRITERS);
    std::thread::scope(|scope| {
        for _ in 0..WRITERS {
            scope.spawn(|| {
                barrier.wait();
                for _ in 0..WRITES {
                    f.decide().unwrap();
                }
            });
        }
    });
    let text = fs::read_to_string(f.log(DECISIONS)).unwrap();
    let mut prev = "0".repeat(64);
    assert_eq!(text.lines().count(), WRITERS * WRITES);
    for (seq, line) in text.lines().enumerate() {
        use super::super::chain::ChainedRecord;
        let record: AuthorityDecisionReceipt = serde_json::from_str(line).unwrap();
        assert_eq!(record.seq, Some(seq as u64));
        assert_eq!(record.prev_hash.as_deref(), Some(prev.as_str()));
        signing::verify_hex(
            &f.store.signer.public_key(),
            &record.signing_bytes(),
            record.sig.as_deref().unwrap(),
        )
        .unwrap();
        prev = signing::sha256_hex(line.as_bytes());
    }
}

#[test]
fn append_recovers_only_an_unterminated_tail_after_a_verified_pinned_prefix() {
    let f = Fixture::new();
    f.decide().unwrap();
    f.decide().unwrap();
    let log = f.log(DECISIONS);
    let original = fs::read_to_string(&log).unwrap();
    let checkpoint = Checkpoint::for_log(&f.store.state, &log).unwrap();
    let first = original.lines().next().unwrap();
    checkpoint
        .write(&Head {
            seq: Some(0),
            hash: signing::sha256_hex(first.as_bytes()),
        })
        .unwrap();
    let torn = format!("{original}{{\"partial\":");
    let edited = torn.replacen("allowed", "forged", 1);
    fs::write(&log, edited.as_bytes()).unwrap();
    assert!(f.decide().is_err());
    assert_eq!(fs::read(&log).unwrap(), edited.as_bytes());

    fs::write(&log, format!("{first}\n{{\"partial\":\n{{\"more\":")).unwrap();
    assert!(f.decide().is_err());
    let mismatched = b"{\"partial\":";
    fs::write(&log, mismatched).unwrap();
    assert!(f.decide().is_err());
    let unpinned = Fixture::new();
    fs::create_dir(unpinned.log(DECISIONS).parent().unwrap()).unwrap();
    fs::write(unpinned.log(DECISIONS), mismatched).unwrap();
    assert!(unpinned.decide().is_err());

    fs::write(&log, torn.as_bytes()).unwrap();
    f.decide().unwrap();
    assert!(fs::read(&log).unwrap().starts_with(torn.as_bytes()));
    assert_eq!(checkpoint.read().unwrap().unwrap().seq, Some(2));
    f.decide().unwrap();
    assert_eq!(checkpoint.read().unwrap().unwrap().seq, Some(3));
}

#[test]
fn a_legacy_prefix_is_bound_to_the_first_signed_record() {
    let f = Fixture::new();
    f.decide().unwrap();
    let log = f.log(DECISIONS);
    let original = fs::read_to_string(&log).unwrap();
    let mut legacy: AuthorityDecisionReceipt = serde_json::from_str(&original).unwrap();
    legacy.seq = None;
    legacy.prev_hash = None;
    legacy.key_id = None;
    legacy.sig = None;
    let first = serde_json::to_string(&legacy).unwrap();
    legacy.decision_id = "older".into();
    let second = serde_json::to_string(&legacy).unwrap();
    let other = Fixture::new();
    let log = other.log(DECISIONS);
    fs::create_dir(log.parent().unwrap()).unwrap();
    fs::write(&log, format!("{first}\r\n\u{2003}\r\n{second}\n")).unwrap();
    other.decide().unwrap();
    let text = fs::read_to_string(&log).unwrap();
    let signed: AuthorityDecisionReceipt =
        serde_json::from_str(text.lines().last().unwrap()).unwrap();
    let input = format!(
        "YANA-LEGACY-PREFIX v2\n{}\n{}",
        signing::sha256_hex(first.as_bytes()),
        signing::sha256_hex(second.as_bytes())
    );
    assert_eq!(signed.seq, Some(0));
    assert_eq!(
        signed.prev_hash,
        Some(signing::sha256_hex(input.as_bytes()))
    );
    other.decide().unwrap();
    let text = fs::read_to_string(&log).unwrap();
    fs::write(&log, format!("{text}{first}\n")).unwrap();
    assert!(other.decide().is_err());
}

#[test]
fn the_number_of_signature_checks_per_normal_append_is_bounded() {
    use super::super::chain::SIGNATURE_CHECKS;

    let f = Fixture::new();
    for _ in 0..3 {
        f.decide().unwrap();
    }
    let cost = || {
        SIGNATURE_CHECKS.with(|count| count.set(0));
        f.decide().unwrap();
        SIGNATURE_CHECKS.with(|count| count.get())
    };
    let short = cost();
    for _ in 0..20 {
        f.decide().unwrap();
    }
    assert!(
        (1..=2).contains(&short),
        "expected one or two tail checks, got {short}"
    );
    assert_eq!(short, cost());
}
