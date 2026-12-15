use super::*;
use std::io::Write;

#[test]
fn sha256_matches_known_vector() {
    // SHA-256("abc") — a standard, published test vector (FIPS 180-2 Appendix B.1)
    let mut f = tempfile::NamedTempFile::new().unwrap();
    f.write_all(b"abc").unwrap();
    let hash = sha256_file(f.path()).unwrap();
    assert_eq!(
        hash,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn sha256_file_larger_than_one_chunk() {
    let mut f = tempfile::NamedTempFile::new().unwrap();
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    f.write_all(&bytes).unwrap();
    assert_eq!(
        sha256_file(f.path()).unwrap(),
        hex_encode(&Sha256::digest(&bytes))
    );
}

#[test]
fn sha256_empty_file() {
    let f = tempfile::NamedTempFile::new().unwrap();
    let hash = sha256_file(f.path()).unwrap();
    // SHA-256 of zero bytes — another published test vector
    assert_eq!(
        hash,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn sha256_missing_file_errors() {
    let result = sha256_file(Path::new("/nonexistent/path/does-not-exist"));
    assert!(result.is_err());
}

#[test]
fn is_private_ip_detects_loopback_and_rfc1918() {
    assert!(is_private_ip("127.0.0.1".parse().unwrap()));
    assert!(is_private_ip("10.0.0.1".parse().unwrap()));
    assert!(is_private_ip("192.168.1.1".parse().unwrap()));
    assert!(is_private_ip("169.254.169.254".parse().unwrap())); // cloud metadata
    assert!(!is_private_ip("8.8.8.8".parse().unwrap()));
}

#[test]
fn hex_encode_produces_lowercase_hex() {
    assert_eq!(hex_encode(&[0xab, 0xcd, 0x01]), "abcd01");
}
