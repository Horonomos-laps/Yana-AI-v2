use super::*;

/// SHA-256 vectors from FIPS 180-4: the replacement for the old hand-written test.
#[test]
fn sha256_known_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// RFC 8032 section 7.1, test 1 (empty message).
#[test]
fn rfc8032_test_vector_1() {
    let secret: [u8; 32] = from_hex(
        "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        32,
    )
    .unwrap()
    .try_into()
    .unwrap();
    let signer = Signer::from_secret(secret);
    assert_eq!(
        to_hex(signer.public_key().as_bytes()),
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    );
    assert_eq!(
        signer.sign_hex(b""),
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    );
}

#[test]
fn hex_decoder_is_strict() {
    assert!(from_hex("00ff", 2).is_ok());
    assert!(from_hex("00FF", 2).is_err(), "uppercase is refused");
    assert!(from_hex("00f", 2).is_err());
    assert!(from_hex("00fg", 2).is_err());
}

#[test]
fn key_id_is_sha256_of_the_raw_public_key() {
    let signer = Signer::from_secret([7u8; 32]);
    assert_eq!(signer.key_id(), sha256_hex(signer.public_key().as_bytes()));
    assert_eq!(signer.key_id().len(), 64);
}

#[test]
fn canonical_bytes_are_pinned() {
    let bytes = Canonical::new("DOMAIN v1")
        .text("a", "x y\nz")
        .optional("b", None)
        .optional("c", Some(""))
        .text("n", "42")
        .finish();
    assert_eq!(
        bytes,
        b"DOMAIN v1\na:5:x y\nz\nb:-\nc:0:\nn:2:42\n".to_vec()
    );
}

#[test]
fn canonical_encoding_cannot_be_confused_across_field_boundaries() {
    let one = Canonical::new("D").text("a", "x").text("b", "y").finish();
    let two = Canonical::new("D").text("a", "x\nb:1:y").finish();
    assert_ne!(one, two);
}

#[test]
fn argv_canonical_form_distinguishes_spaces_from_separate_args() {
    let joined = canonical_argv(&["a b".to_string()]);
    let split = canonical_argv(&["a".to_string(), "b".to_string()]);
    assert_ne!(joined, split);
    assert_eq!(
        canonical_argv(&["a".to_string()]),
        [&1u64.to_be_bytes()[..], b"a"].concat()
    );
}

#[test]
fn random_ids_are_128_bit_hex_and_differ() {
    let a = random_id_hex().unwrap();
    let b = random_id_hex().unwrap();
    assert_eq!(a.len(), 32);
    assert_ne!(a, b);
}

#[test]
fn sign_verify_round_trip_wrong_key_and_tamper() {
    let signer = Signer::from_secret([1u8; 32]);
    let other = Signer::from_secret([2u8; 32]);
    let signature = signer.sign_hex(b"message");
    assert!(verify_hex(&signer.public_key(), b"message", &signature).is_ok());
    assert!(verify_hex(&signer.public_key(), b"messagE", &signature).is_err());
    assert!(verify_hex(&other.public_key(), b"message", &signature).is_err());
    assert!(verify_hex(&signer.public_key(), b"message", &signature.to_uppercase()).is_err());
}

#[test]
fn public_key_file_format_is_strict() {
    let dir = tempfile::tempdir().unwrap();
    let signer = Signer::from_secret([3u8; 32]);
    let path = dir.path().join("k.pub");
    fs::write(&path, public_key_text(&signer.public_key())).unwrap();
    assert_eq!(
        read_public_key_file(&path).unwrap().as_bytes(),
        signer.public_key().as_bytes()
    );
    let text = public_key_text(&signer.public_key());
    for bad in [
        text.trim_end().to_string(),
        format!("{text}\n"),
        text.to_uppercase(),
        format!(" {text}"),
    ] {
        fs::write(&path, &bad).unwrap();
        assert!(read_public_key_file(&path).is_err(), "accepted {bad:?}");
    }
}
