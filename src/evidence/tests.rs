use super::*;
use signing::Signer;

pub(super) fn signer() -> Signer {
    // Fixed test key: RFC 8032 test 1 secret.
    let secret: [u8; 32] = signing::from_hex(
        "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        32,
    )
    .unwrap()
    .try_into()
    .unwrap();
    signing_test_signer(secret)
}

fn signing_test_signer(secret: [u8; 32]) -> Signer {
    // `Signer::from_secret` is private to the module; go through the key store instead.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("signing-key.hex");
    std::fs::write(&path, format!("{}\n", signing::to_hex(&secret))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    signing::load_signer_from(dir.path()).unwrap()
}

pub(super) fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

fn fixed_time() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-11T10:20:30Z")
        .unwrap()
        .with_timezone(&Utc)
}

const ID: &str = "00112233445566778899aabbccddeeff";

pub(super) fn receipt(body: &str, exit: i32) -> String {
    make_receipt(
        &signer(),
        exit,
        body,
        &argv(&["cargo", "test"]),
        fixed_time(),
        ID.to_string(),
    )
    .unwrap()
}

#[test]
fn genuine_round_trips() {
    let body = "3 passed, 0 failed\n";
    let line = receipt(body, 0);
    match verify_receipt(&signer().public_key(), body, &line) {
        Verdict::Authentic {
            exit,
            key_id,
            time,
            id,
        } => {
            assert_eq!(exit, 0);
            assert_eq!(key_id, signer().key_id());
            assert_eq!(time, "2026-12-11T10:20:30Z");
            assert_eq!(id, ID);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn receipt_line_layout_is_pinned() {
    let line = receipt("ok\n", 7);
    let tokens: Vec<&str> = line.split(' ').collect();
    assert_eq!(tokens.len(), 10);
    assert_eq!(&tokens[..3], ["YANA-EVIDENCE", "v2", "ed25519"]);
    assert_eq!(tokens[4], "7");
    assert_eq!(tokens[7], "2026-12-11T10:20:30Z");
    assert_eq!(tokens[8], ID);
    assert_eq!(tokens[9].len(), 128);
}

#[test]
fn signing_bytes_are_pinned() {
    let fields = ReceiptFields {
        key_id: "k".into(),
        exit: 1,
        output_sha256: "o".into(),
        argv_sha256: "a".into(),
        time: "t".into(),
        id: "i".into(),
    };
    let expected = "YANA-EVIDENCE v2\nversion:1:2\nalgorithm:7:ed25519\nkey_id:1:k\nexit:1:1\noutput_sha256:1:o\nargv_sha256:1:a\ntime:1:t\nid:1:i\n";
    assert_eq!(fields.signing_bytes(), expected.as_bytes());
}

#[test]
fn forged_body_fails() {
    let line = receipt("1 passed, 2 failed\n", 1);
    let verdict = verify_receipt(&signer().public_key(), "3 passed, 0 failed\n", &line);
    assert_eq!(
        verdict,
        Verdict::Invalid("output altered: hash mismatch".into())
    );
}

#[test]
fn wrong_key_fails() {
    let line = receipt("ok\n", 0);
    let other = signing_test_signer([9u8; 32]);
    match verify_receipt(&other.public_key(), "ok\n", &line) {
        Verdict::Invalid(why) => assert!(why.contains("different key"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_forged_receipt_that_claims_the_right_key_id_fails_the_signature() {
    let real = signer();
    let attacker = signing_test_signer([5u8; 32]);
    let body = "ok\n";
    // Attacker builds a receipt that names the real key but signs with its own key.
    let fields = ReceiptFields {
        key_id: real.key_id().to_string(),
        exit: 0,
        output_sha256: sha256_hex(body.as_bytes()),
        argv_sha256: sha256_hex(&canonical_argv(&argv(&["x"]))),
        time: "2026-12-11T10:20:30Z".into(),
        id: ID.into(),
    };
    let sig = attacker.sign_hex(&fields.signing_bytes());
    let line = format!(
        "{TAG_V2} ed25519 {} 0 {} {} {} {} {sig}",
        fields.key_id, fields.output_sha256, fields.argv_sha256, fields.time, fields.id
    );
    match verify_receipt(&real.public_key(), body, &line) {
        Verdict::Invalid(why) => assert!(why.contains("signature invalid"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn swapped_exit_code_fails() {
    let body = "FAIL: 2 tests failed\n";
    let line = receipt(body, 1);
    let mut tokens: Vec<String> = line.split(' ').map(String::from).collect();
    tokens[4] = "0".into();
    let forged = tokens.join(" ");
    assert!(matches!(
        verify_receipt(&signer().public_key(), body, &forged),
        Verdict::Invalid(_)
    ));
}

#[test]
fn every_signed_field_is_covered_by_the_signature() {
    let body = "ok\n";
    let line = receipt(body, 0);
    let public = signer().public_key();
    let flip = |text: &str| -> String {
        let mut chars: Vec<char> = text.chars().collect();
        let last = chars.len() - 1;
        chars[last] = if chars[last] == '0' { '1' } else { '0' };
        chars.into_iter().collect()
    };
    // argv hash, time, id: change each, keep the shape valid.
    for index in [6usize, 7, 8] {
        let mut tokens: Vec<String> = line.split(' ').map(String::from).collect();
        tokens[index] = flip(&tokens[index]);
        let verdict = verify_receipt(&public, body, &tokens.join(" "));
        match verdict {
            Verdict::Invalid(why) => assert!(
                why.contains("signature invalid") || why.contains("RFC 3339"),
                "field {index}: {why}"
            ),
            other => panic!("field {index}: {other:?}"),
        }
    }
}

#[test]
fn argv_hash_distinguishes_spaces_from_separate_args() {
    let a = make_receipt(
        &signer(),
        0,
        "x\n",
        &argv(&["a b"]),
        fixed_time(),
        ID.into(),
    )
    .unwrap();
    let b = make_receipt(
        &signer(),
        0,
        "x\n",
        &argv(&["a", "b"]),
        fixed_time(),
        ID.into(),
    )
    .unwrap();
    assert_ne!(a.split(' ').nth(6), b.split(' ').nth(6));
}

#[test]
fn fields_with_whitespace_are_rejected_on_both_sides() {
    let mut fields = ReceiptFields {
        key_id: "k".into(),
        exit: 0,
        output_sha256: "o".into(),
        argv_sha256: "a".into(),
        time: "t".into(),
        id: "i".into(),
    };
    assert!(fields.check_tokens().is_ok());
    for bad in ["a b", "a\nb", "a\tb", "a\rb", ""] {
        fields.id = bad.into();
        assert!(fields.check_tokens().is_err(), "accepted {bad:?}");
    }
    // And the signer refuses to emit one.
    assert!(make_receipt(
        &signer(),
        0,
        "x\n",
        &argv(&["x"]),
        fixed_time(),
        "bad id".into()
    )
    .is_err());
}

#[test]
fn a_receipt_with_extra_tokens_or_trailing_space_is_malformed() {
    let line = receipt("ok\n", 0);
    for bad in [
        format!("{line} extra"),
        format!("{line} "),
        line.replacen(' ', "  ", 1),
    ] {
        assert!(
            matches!(
                verify_receipt(&signer().public_key(), "ok\n", &bad),
                Verdict::Invalid(_)
            ),
            "a malformed receipt was accepted"
        );
    }
}

#[test]
fn a_v1_receipt_is_legacy_not_verified() {
    let v1 = "YANA-EVIDENCE v1 0 aabbccdd eeff0011";
    assert_eq!(
        verify_receipt(&signer().public_key(), "ok\n", v1),
        Verdict::Legacy
    );
}

#[test]
fn non_utc_or_malformed_time_is_refused() {
    let body = "ok\n";
    let line = receipt(body, 0);
    let mut tokens: Vec<String> = line.split(' ').map(String::from).collect();
    tokens[7] = "2026-12-11T10:20:30+07:00".into();
    assert!(matches!(
        verify_receipt(&signer().public_key(), body, &tokens.join(" ")),
        Verdict::Invalid(_)
    ));
    tokens[7] = "yesterday".into();
    assert!(matches!(
        verify_receipt(&signer().public_key(), body, &tokens.join(" ")),
        Verdict::Invalid(_)
    ));
}
