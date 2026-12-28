use super::address_tests::{names, public};
use super::*;
use std::cell::RefCell;
use std::collections::HashMap;

struct Fake {
    pages: HashMap<String, (u16, Option<String>, Vec<u8>)>,
    contacted: RefCell<Vec<String>>,
    seen_headers: RefCell<Vec<usize>>,
}

impl Fake {
    fn new(pages: Vec<(&str, u16, Option<&str>, &str)>) -> Self {
        let pages = pages
            .into_iter()
            .map(|(u, s, l, b)| {
                (
                    u.to_string(),
                    (s, l.map(str::to_string), b.as_bytes().to_vec()),
                )
            })
            .collect();
        Self {
            pages,
            contacted: RefCell::new(Vec::new()),
            seen_headers: RefCell::new(Vec::new()),
        }
    }
}

impl Transport for Fake {
    fn get(
        &self,
        url: &Url,
        headers: &[(String, String)],
        _max: usize,
    ) -> Result<HttpReply, CapabilityError> {
        self.contacted.borrow_mut().push(url.to_string());
        self.seen_headers.borrow_mut().push(headers.len());
        let (status, location, body) =
            self.pages
                .get(url.as_str())
                .cloned()
                .unwrap_or((404, None, Vec::new()));
        Ok(HttpReply {
            status,
            location,
            body,
        })
    }
}

fn key() -> Vec<(String, String)> {
    vec![("Authorization".to_string(), "Bearer k".to_string())]
}

#[test]
fn a_redirect_to_an_internal_address_is_never_contacted() {
    let fake = Fake::new(vec![(
        "https://example.com/a",
        302,
        Some("https://169.254.169.254/latest/"),
        "",
    )]);
    let error = get_checked(&fake, &public, "https://example.com/a", &[], 1000).unwrap_err();
    assert!(
        error.to_string().contains("internal or reserved"),
        "{error}"
    );
    assert_eq!(
        fake.contacted.borrow().as_slice(),
        ["https://example.com/a"],
        "the internal target was not connected to"
    );
}

#[test]
fn a_redirect_to_a_non_https_or_a_name_that_resolves_internally_is_refused() {
    let table = names(&[("inner.example", "10.0.0.9")]);
    let to_http = Fake::new(vec![(
        "https://example.com/a",
        301,
        Some("http://example.com/b"),
        "",
    )]);
    assert!(get_checked(&to_http, &table, "https://example.com/a", &[], 1000).is_err());
    let to_inner = Fake::new(vec![(
        "https://example.com/a",
        301,
        Some("https://inner.example/x"),
        "",
    )]);
    assert!(get_checked(&to_inner, &table, "https://example.com/a", &[], 1000).is_err());
    assert_eq!(to_inner.contacted.borrow().len(), 1);
}

#[test]
fn relative_redirects_are_followed_and_a_loop_stops() {
    let fake = Fake::new(vec![
        ("https://example.com/a", 302, Some("/b"), ""),
        ("https://example.com/b", 200, None, "done"),
    ]);
    assert_eq!(
        get_checked(&fake, &public, "https://example.com/a", &[], 1000)
            .unwrap()
            .body,
        b"done"
    );
    let looping = Fake::new(vec![("https://example.com/a", 302, Some("/a"), "")]);
    let error = get_checked(&looping, &public, "https://example.com/a", &[], 1000).unwrap_err();
    assert!(error.to_string().contains("redirects"), "{error}");
    assert_eq!(looping.contacted.borrow().len(), MAX_HOPS + 1);
}

#[test]
fn credentials_are_not_sent_to_a_different_host_after_a_redirect() {
    let fake = Fake::new(vec![
        (
            "https://example.com/a",
            302,
            Some("https://other.example/b"),
            "",
        ),
        ("https://other.example/b", 200, None, "ok"),
    ]);
    get_checked(&fake, &public, "https://example.com/a", &key(), 1000).unwrap();
    assert_eq!(
        fake.seen_headers.borrow().as_slice(),
        [1, 0],
        "the key went to the first host only"
    );
}

#[test]
fn a_forbidden_start_url_is_never_contacted() {
    let fake = Fake::new(vec![]);
    for bad in [
        "https://127.0.0.1/",
        "http://example.com/",
        "https://[::ffff:169.254.169.254]/",
    ] {
        assert!(get_checked(&fake, &public, bad, &key(), 1000).is_err());
    }
    assert!(fake.contacted.borrow().is_empty());
}

#[test]
fn five_redirects_then_a_page_is_fine_and_a_sixth_is_refused_without_resolving_it() {
    let mut pages = Vec::new();
    for n in 0..5 {
        pages.push((
            format!("https://example.com/{n}"),
            302,
            Some(format!("/{}", n + 1)),
            String::new(),
        ));
    }
    pages.push((
        "https://example.com/5".to_string(),
        200,
        None,
        "end".to_string(),
    ));
    let fake = Fake::new(
        pages
            .iter()
            .map(|(u, s, l, b)| (u.as_str(), *s, l.as_deref(), b.as_str()))
            .collect(),
    );
    assert_eq!(
        get_checked(&fake, &public, "https://example.com/0", &[], 1000)
            .unwrap()
            .body,
        b"end"
    );
    let resolved = RefCell::new(0usize);
    let counting = |_: &str| {
        *resolved.borrow_mut() += 1;
        Ok(vec!["93.184.216.34".parse().unwrap()])
    };
    let endless = Fake::new(vec![("https://example.com/a", 302, Some("/a"), "")]);
    assert!(get_checked(&endless, &counting, "https://example.com/a", &[], 1000).is_err());
    assert_eq!(
        *resolved.borrow(),
        MAX_HOPS + 1,
        "the start and five redirect targets, not a sixth"
    );
}

#[test]
fn a_3xx_without_location_and_a_304_are_returned_not_followed() {
    let fake = Fake::new(vec![
        ("https://example.com/a", 302, None, "page"),
        ("https://example.com/b", 304, Some("/a"), ""),
    ]);
    assert_eq!(
        get_checked(&fake, &public, "https://example.com/a", &[], 1000)
            .unwrap()
            .status,
        302
    );
    assert_eq!(
        get_checked(&fake, &public, "https://example.com/b", &[], 1000)
            .unwrap()
            .status,
        304
    );
}

#[test]
fn credentials_follow_a_same_origin_redirect_but_not_a_different_port() {
    let same = Fake::new(vec![
        ("https://example.com/a", 302, Some("/b"), ""),
        ("https://example.com/b", 200, None, "ok"),
    ]);
    get_checked(&same, &public, "https://example.com/a", &key(), 1000).unwrap();
    assert_eq!(same.seen_headers.borrow().as_slice(), [1, 1]);
    let other_port = Fake::new(vec![
        (
            "https://example.com/a",
            302,
            Some("https://example.com:8443/b"),
            "",
        ),
        ("https://example.com:8443/b", 200, None, "ok"),
    ]);
    get_checked(&other_port, &public, "https://example.com/a", &key(), 1000).unwrap();
    assert_eq!(
        other_port.seen_headers.borrow().as_slice(),
        [1, 0],
        "another port is another origin"
    );
}
