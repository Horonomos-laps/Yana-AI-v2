use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;

use super::super::test_store::Fake;
use super::*;

const TEST_KEY: &str = "sk-test";

/// Answers one request on loopback and returns the request's header lines.
fn serve(status: &str, extra_header: &str, body: String) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/models", listener.local_addr().unwrap());
    let head = format!(
        "HTTP/1.1 {status}\r\n{extra_header}content-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let timeout = Some(Duration::from_secs(5));
        stream.set_read_timeout(timeout).unwrap();
        stream.set_write_timeout(timeout).unwrap();
        let mut reader = BufReader::new(stream);
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            lines.push(line.trim_end().to_ascii_lowercase());
        }
        let mut stream = reader.into_inner();
        // The client may close the connection before reading the body.
        let _ = stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(body.as_bytes()));
        lines
    });
    (url, handle)
}

#[test]
fn each_header_style_is_sent_as_the_provider_expects() {
    for (auth, expected) in [
        (Auth::Bearer, "authorization: bearer sk-test"),
        (Auth::Anthropic, "x-api-key: sk-test"),
        (Auth::Google, "x-goog-api-key: sk-test"),
    ] {
        let (url, server) = serve("200 OK", "", r#"{"data":[]}"#.into());
        assert_eq!(fetch(&url, auth, TEST_KEY).unwrap(), r#"{"data":[]}"#);
        let headers = server.join().unwrap();
        assert!(headers.iter().any(|line| line == expected), "{auth:?}");
        assert!(headers
            .iter()
            .any(|line| line == "accept: application/json"));
        assert_eq!(
            headers
                .iter()
                .any(|line| line == "anthropic-version: 2023-06-01"),
            auth == Auth::Anthropic
        );
    }
}

#[test]
fn a_failed_status_does_not_report_the_body() {
    let (url, server) = serve("401 Unauthorized", "", "sk-test is wrong".into());
    let error = fetch(&url, Auth::Bearer, TEST_KEY).unwrap_err().to_string();
    assert_eq!(
        error,
        "the provider rejected this key; check it or save a new one (HTTP 401)"
    );
    server.join().unwrap();
}

#[test]
fn a_redirect_is_not_followed() {
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    target.set_nonblocking(true).unwrap();
    let location = format!(
        "location: http://{}/elsewhere\r\n",
        target.local_addr().unwrap()
    );
    let (url, server) = serve("302 Found", &location, String::new());
    assert_eq!(
        fetch(&url, Auth::Bearer, TEST_KEY).unwrap_err().to_string(),
        "HTTP 302"
    );
    server.join().unwrap();
    assert_eq!(
        target.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn a_body_that_repeats_the_key_or_is_too_large_is_not_returned() {
    let (url, server) = serve("200 OK", "", r#"{"echo":"sk-test"}"#.into());
    let error = fetch(&url, Auth::Bearer, TEST_KEY).unwrap_err().to_string();
    assert_eq!(
        error,
        "the provider's answer repeats the key, so it is not printed"
    );
    server.join().unwrap();

    let (url, server) = serve("200 OK", "", "a".repeat(MAX_LIST_BYTES as usize + 1));
    assert_eq!(
        fetch(&url, Auth::Bearer, TEST_KEY).unwrap_err().to_string(),
        "the model list could not be read, or is larger than 4000000 bytes"
    );
    server.join().unwrap();
}

#[test]
fn nothing_is_requested_without_a_stored_key_a_known_list_or_a_person() {
    let no_request = |_: &str, _: Auth, _: &str| panic!("provider should not be contacted");
    let empty = Fake::default();
    assert!(list("openai", false, &empty, no_request)
        .unwrap_err()
        .to_string()
        .contains("no key"));
    assert!(list("openai", true, &empty, no_request)
        .unwrap_err()
        .to_string()
        .contains("agent"));
    assert!(list("mistral", false, &empty, no_request)
        .unwrap_err()
        .to_string()
        .contains("no model list"));
    for name in ["custom", "9router", "ollama", "", "../openai"] {
        assert!(list(name, false, &empty, no_request).is_err(), "{name:?}");
    }
}

#[test]
fn every_listed_endpoint_is_a_catalog_provider_over_https() {
    for (name, url, _) in ENDPOINTS {
        assert_eq!(account_for(name).unwrap().0, *name);
        assert!(url.starts_with("https://"), "{name}");
    }
}

#[test]
fn aliases_use_the_catalog_account_and_clean_the_stored_key() {
    let store = Fake::with("ANTHROPIC_API_KEY", " sk-test\r\n");
    let body = list(" ClAuDe\t", false, &store, |url, auth, key| {
        assert_eq!(url, "https://api.anthropic.com/v1/models?limit=1000");
        assert_eq!(auth, Auth::Anthropic);
        assert!(key == TEST_KEY);
        Ok(r#"{"data":[]}"#.into())
    })
    .unwrap();
    assert_eq!(body, r#"{"data":[]}"#);

    let store = Fake::with("ANTHROPIC_API_KEY", "sk-test invalid");
    let error = list("claude", false, &store, |_, _, _| unreachable!()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "a key can only hold printable ASCII characters, with no spaces or line breaks"
    );
}

#[test]
fn a_stored_key_must_be_text_before_requesting_models() {
    let store = Fake::with_bytes("OPENAI_API_KEY", b"fake-non-text-value\xff");
    let error = list("openai", false, &store, |_, _, _| unreachable!()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the stored key for OPENAI_API_KEY is not text"
    );
}
