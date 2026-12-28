//! A provider on this machine that gives one prepared answer.

use super::http::{Connection, Limits, Reach};
use crate::model::provider_error::ProviderError;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

/// Not a real key. No test may find it in an error or a debug output.
pub(super) const KEY: &str = "sk-test-DO-NOT-SHOW-1234";

pub(super) struct Server {
    pub(super) url: String,
    /// What the client sent, head and body. Nothing arrives when nobody connected.
    pub(super) request: Receiver<String>,
}

impl Server {
    pub(super) fn connection(&self) -> Connection {
        Connection::new(self.url.clone(), Reach::Local).with_limits(quick())
    }

    pub(super) fn received(&self) -> String {
        self.request.recv_timeout(Duration::from_secs(5)).unwrap()
    }
}

pub(super) fn quick() -> Limits {
    Limits {
        response: Some(Duration::from_secs(5)),
        silence: Duration::from_millis(400),
        total: Some(Duration::from_secs(5)),
    }
}

/// Answers once with `answer` as it is and closes the connection.
pub(super) fn serve_raw(answer: String) -> Server {
    start(answer, Duration::ZERO)
}

/// The same, but keeps the connection open and silent for a while.
pub(super) fn serve_then_hang(answer: String) -> Server {
    start(answer, Duration::from_secs(3))
}

/// A stream: no length, so the end of the connection is the end of the body.
pub(super) fn stream_of(events: &[&str]) -> String {
    let lines: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{lines}"
    )
}

pub(super) fn serve_events(events: &[&str]) -> Server {
    serve_raw(stream_of(events))
}

/// `header` is empty or whole lines, each ending in a line break.
pub(super) fn serve_status(status: &str, header: &str, body: &str) -> Server {
    serve_raw(format!(
        "HTTP/1.1 {status}\r\n{header}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    ))
}

fn start(answer: String, hold: Duration) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (sender, request) = channel();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = sender.send(read_request(&stream));
        // The client may hang up first; that is what some tests are about.
        let _ = stream.write_all(answer.as_bytes());
        std::thread::sleep(hold);
    });
    Server {
        url: format!("http://{address}/v1/chat/completions"),
        request,
    }
}

fn read_request(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    let mut length = 0;
    while !head.ends_with("\r\n\r\n") {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        head.push_str(&line);
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    head + &String::from_utf8_lossy(&body)
}

/// The classified error inside, after checking that no form of the error shows the key.
pub(super) fn typed(error: &anyhow::Error) -> ProviderError {
    assert_no_key(error);
    error
        .downcast_ref::<ProviderError>()
        .cloned()
        .unwrap_or_else(|| panic!("not classified: {error:#}"))
}

pub(super) fn assert_no_key(error: &anyhow::Error) {
    for shown in [
        format!("{error}"),
        format!("{error:#}"),
        format!("{error:?}"),
        format!("{error:#?}"),
    ] {
        assert!(!shown.contains("DO-NOT-SHOW"), "{shown}");
    }
}
