use super::*;
use crate::chat::testing::{
    assert_no_key, quick, serve_raw, serve_status, serve_then_hang, typed, KEY,
};
use crate::model::provider_error::ProviderErrorKind;
use serde_json::json;
use std::io::Read;

fn key_header() -> [Header; 1] {
    [("authorization", secret(&format!("Bearer {KEY}")).unwrap())]
}

fn post(connection: &Connection) -> Result<Response<Body>> {
    connection.post("openai", &key_header(), &json!({"q": 1}))
}

#[test]
fn a_redirect_is_a_failure_and_the_key_does_not_travel() {
    for status in ["301 Moved", "302 Found", "307 Temporary", "308 Permanent"] {
        let elsewhere = serve_status("200 OK", "", "{}");
        let location = format!("location: {}\r\n", elsewhere.url);
        let server = serve_status(status, &location, "");
        let error = typed(&post(&server.connection()).unwrap_err());
        assert!(error.status.is_some_and(|status| status / 100 == 3));
        assert!(server.received().contains(KEY));
        assert!(elsewhere.request.try_recv().is_err(), "{status} followed");
    }
}

#[test]
fn a_rejected_key_a_forbidden_request_and_a_bad_request_stay_apart() {
    let body = format!(r#"{{"error":"Incorrect API key provided: {KEY}"}}"#);
    for (line, status, kind) in [
        ("401 Unauthorized", 401, ProviderErrorKind::Auth),
        ("403 Forbidden", 403, ProviderErrorKind::Auth),
        ("400 Bad Request", 400, ProviderErrorKind::BadRequest),
        ("529 Overloaded", 529, ProviderErrorKind::Overloaded),
    ] {
        let server = serve_status(line, "", &body);
        let error = typed(&post(&server.connection()).unwrap_err());
        assert_eq!((error.status, error.kind), (Some(status), kind));
    }
}

#[test]
fn a_silent_server_is_a_timeout() {
    let started = std::time::Instant::now();
    let head = "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\nfirst";
    let server = serve_then_hang(head.to_string());
    let response = post(&server.connection()).unwrap();
    let mut read = Vec::new();
    let mut reader = response.into_body().into_reader();
    let error = ureq::Error::from(reader.read_to_end(&mut read).unwrap_err());
    let error = typed(&transport_failure("openai", &error));
    assert_eq!(error.kind, ProviderErrorKind::Timeout);
    assert_eq!(read, b"first");
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn nothing_listening_is_a_network_failure() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    drop(listener);
    let error = typed(&post(&Connection::new(url, Reach::Local)).unwrap_err());
    assert_eq!(error.kind, ProviderErrorKind::Network);
    assert_eq!(error.status, None);
}

#[test]
fn a_local_provider_must_be_on_this_machine() {
    for elsewhere in [
        "http://192.0.2.1/v1",
        "http://127.0.0.1.example.com/v1",
        "http://localhost.example.com/v1",
        "http://localhost@192.0.2.1/v1",
        "http://0.0.0.0/v1",
        "ftp://127.0.0.1/v1",
        "not a url",
    ] {
        let connection = Connection::new(elsewhere, Reach::Local).with_limits(quick());
        let error = post(&connection).unwrap_err().to_string();
        assert!(error.contains("on this machine"), "{elsewhere}: {error}");
    }
}

#[test]
fn a_remote_provider_is_never_contacted_in_the_clear_or_on_this_machine() {
    for reach in [Reach::BuiltIn, Reach::Entered] {
        let server = serve_raw(String::new());
        let connection = Connection::new(server.url.clone(), reach).with_limits(quick());
        assert_no_key(&post(&connection).unwrap_err());
        assert!(server.request.try_recv().is_err(), "{reach:?} connected");
    }
    let hidden = Connection::new("https://127.0.0.1:1/v1", Reach::Entered);
    let error = post(&hidden).unwrap_err().to_string();
    assert!(error.contains("internal or reserved"), "{error}");
}

#[test]
fn a_key_is_masked_and_a_broken_one_is_refused_without_repeating_it() {
    let shown = format!("{:?}", key_header());
    assert!(!shown.contains("DO-NOT-SHOW"), "{shown}");
    let error = secret(&format!("{KEY}\r\nx-other: 1")).unwrap_err();
    assert_no_key(&error);
}
