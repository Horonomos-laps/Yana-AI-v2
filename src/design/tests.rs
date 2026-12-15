use super::*;

#[test]
fn cgnat_range_is_blocked_alibaba_cloud_metadata_included() {
    // REPRODUCTION: before this fix, is_private_ip returned false for
    // this exact address -- confirmed live against the pre-fix code.
    assert!(is_private_ip("100.100.100.200".parse().unwrap()));
    // Boundary check: the whole /10 block, not just the one known IP.
    assert!(is_private_ip("100.64.0.0".parse().unwrap()));
    assert!(is_private_ip("100.127.255.255".parse().unwrap()));
    // Just outside the block on both sides must NOT be flagged.
    assert!(!is_private_ip("100.63.255.255".parse().unwrap()));
    assert!(!is_private_ip("100.128.0.0".parse().unwrap()));
}

#[test]
fn rfc1918_loopback_and_link_local_ipv4_still_blocked() {
    assert!(is_private_ip("127.0.0.1".parse().unwrap()));
    assert!(is_private_ip("10.0.0.1".parse().unwrap()));
    assert!(is_private_ip("172.16.0.1".parse().unwrap()));
    assert!(is_private_ip("192.168.1.1".parse().unwrap()));
    assert!(is_private_ip("169.254.1.1".parse().unwrap()));
    assert!(is_private_ip("0.0.0.0".parse().unwrap()));
}

#[test]
fn genuinely_public_ipv4_is_not_blocked() {
    assert!(!is_private_ip("8.8.8.8".parse().unwrap()));
    assert!(!is_private_ip("1.1.1.1".parse().unwrap()));
}

#[test]
fn ipv6_loopback_unique_local_and_link_local_are_blocked() {
    assert!(is_private_ip("::1".parse().unwrap()));
    assert!(is_private_ip("fc00::1".parse().unwrap()));
    assert!(is_private_ip("fd12:3456::1".parse().unwrap()));
    assert!(is_private_ip("fe80::1".parse().unwrap()));
}

#[test]
fn ipv4_mapped_ipv6_cgnat_bypass_is_blocked() {
    // REPRODUCTION: before this fix, an IPv4-mapped IPv6 literal
    // wasn't unwrapped at all -- ::ffff:100.100.100.200 classified as
    // "not loopback, not unspecified" and passed straight through,
    // even after the plain-IPv4 CGNAT fix, since the V6 match arm
    // never looked at the embedded V4 address.
    assert!(is_private_ip("::ffff:100.100.100.200".parse().unwrap()));
    assert!(is_private_ip("::ffff:127.0.0.1".parse().unwrap()));
    assert!(!is_private_ip("::ffff:8.8.8.8".parse().unwrap()));
}

#[test]
fn genuinely_public_ipv6_is_not_blocked() {
    assert!(!is_private_ip("2606:4700:4700::1111".parse().unwrap())); // Cloudflare DNS
}
