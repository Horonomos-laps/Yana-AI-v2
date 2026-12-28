use super::*;
use std::net::IpAddr;

pub(super) fn public(_: &str) -> std::io::Result<Vec<IpAddr>> {
    Ok(vec!["93.184.216.34".parse().unwrap()])
}

pub(super) fn names(
    map: &'static [(&'static str, &'static str)],
) -> impl Fn(&str) -> std::io::Result<Vec<IpAddr>> {
    let table: std::collections::HashMap<&str, &str> = map.iter().copied().collect();
    move |host| {
        Ok(vec![table
            .get(host)
            .unwrap_or(&"93.184.216.34")
            .parse()
            .unwrap()])
    }
}

#[test]
fn only_plain_public_https_urls_pass() {
    assert!(check_public_https("https://example.com/search?q=x", &public).is_ok());
    for bad in [
        "http://example.com/",
        "ftp://example.com/",
        "file:///etc/hosts",
        "https://user:pw@example.com/",
        "https://localhost/",
        "https://LOCALHOST./",
        "https://app.localhost/",
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://10.0.0.5/",
        "https://192.168.1.1/",
        "https://169.254.169.254/latest/meta-data/",
        "https://[::ffff:169.254.169.254]/",
        "https://[::ffff:127.0.0.1]/",
        "https://100.100.100.200/",
        "https://100.64.0.1/",
        "https://[fe80::1]/",
        "https://[fc00::1]/",
        "https://[ff02::1]/",
        "not a url",
        "",
    ] {
        assert!(check_public_https(bad, &public).is_err(), "{bad}");
    }
}

#[test]
fn a_name_that_resolves_to_an_internal_address_is_refused() {
    let table = names(&[
        ("evil.example", "169.254.169.254"),
        ("lan.example", "10.1.2.3"),
    ]);
    assert!(check_public_https("https://evil.example/", &table).is_err());
    assert!(check_public_https("https://lan.example/", &table).is_err());
    let mixed = |_: &str| {
        Ok(vec![
            "93.184.216.34".parse().unwrap(),
            "127.0.0.1".parse().unwrap(),
        ])
    };
    assert!(
        check_public_https("https://mixed.example/", &mixed).is_err(),
        "any internal answer refuses"
    );
    let none = |_: &str| Ok(Vec::new());
    assert!(check_public_https("https://empty.example/", &none).is_err());
    let failing = |_: &str| Err(std::io::Error::other("no dns"));
    assert!(check_public_https("https://down.example/", &failing).is_err());
}

#[test]
fn special_purpose_addresses_are_refused_too() {
    for bad in [
        "https://255.255.255.255/",
        "https://224.0.0.1/",
        "https://0.1.2.3/",
        "https://240.0.0.1/",
        "https://198.18.0.1/",
        "https://192.0.0.8/",
        "https://192.0.2.1/",
        "https://198.51.100.1/",
        "https://203.0.113.1/",
        "https://[64:ff9b::a9fe:a9fe]/",
        "https://[::7f00:1]/",
        "https://[2002:7f00:1::]/",
        "https://[2001::1]/",
        "https://[fec0::1]/",
        "https://[2001:db8::1]/",
        "https://192.88.99.1/",
        "https://[2001:20::1]/",
        "https://[2001:1ff::1]/",
        "https://[2002:5db8:d822::1]/",
        "https://[3fff:fff::1]/",
        "https://[4000::1]/",
    ] {
        assert!(check_public_https(bad, &public).is_err(), "{bad}");
    }
    for fine in [
        "https://[2001:200::1]/",
        "https://[2001:4860:4860::8888]/",
        "https://[3fff:1000::1]/",
        "https://93.184.216.34/",
        "https://[2606:2800:220:1:248:1893:25c8:1946]/",
    ] {
        assert!(check_public_https(fine, &public).is_ok(), "{fine}");
    }
}

#[test]
fn a_mixed_case_host_and_a_resolver_failure_are_handled() {
    assert!(check_public_https("https://ExAmPlE.COM/", &public).is_ok());
    assert!(check_public_https("https://LocalHost/", &public).is_err());
    let failing = |_: &str| Err(std::io::Error::other("no dns"));
    assert!(
        matches!(
            check_public_https("https://down.example/", &failing),
            Err(CapabilityError::External { .. })
        ),
        "a network failure is not bad input"
    );
}
