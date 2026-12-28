use super::*;
use crate::chat::testing::{serve_raw, serve_status, typed, Server};
use crate::model::provider_error::ProviderErrorKind;

/// A stand-in for the daemon; the real one is never contacted.
fn ollama(server: &Server) -> Ollama {
    Ollama {
        base: server.connection(),
    }
}

fn first_line(server: &Server) -> String {
    server.received().lines().next().unwrap().to_string()
}

#[test]
fn installed_models_are_read_from_a_success() {
    let server = serve_status("200 OK", "", r#"{"models":[{"name":"llama3.2:latest"}]}"#);
    let models = ollama(&server).installed().unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].name, "llama3.2:latest");
    assert!(first_line(&server).ends_with("/api/tags HTTP/1.1"));
}

#[test]
fn a_failed_status_is_an_error_not_an_empty_list() {
    let body = r#"{"error":"model \"ghost\" not found, try pulling it first"}"#;
    let server = serve_status("500 Internal Server Error", "", body);
    let error = ollama(&server).installed().unwrap_err();
    assert_eq!(typed(&error).status, Some(500));
    assert!(error.to_string().contains("500"), "{error}");
    let server = serve_status("404 Not Found", "", body);
    let error = ollama(&server).running().unwrap_err();
    assert!(error.to_string().contains("404"), "{error}");
}

#[test]
fn a_success_without_the_list_is_an_error() {
    let server = serve_status("200 OK", "", r#"{"unexpected_shape":true}"#);
    let error = ollama(&server).installed().unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");
}

#[test]
fn the_first_installed_model_is_detected_and_any_problem_means_none() {
    let two = r#"{"models":[{"name":"llama3.2:latest"},{"name":"qwen2.5:7b"}]}"#;
    let detect = |status: &str, body: &str| ollama(&serve_status(status, "", body)).detect_model();
    assert_eq!(detect("200 OK", two).as_deref(), Some("llama3.2:latest"));
    assert_eq!(detect("200 OK", r#"{"models":[]}"#), None);
    assert_eq!(detect("200 OK", "{}"), None);
    assert_eq!(detect("500 Oops", two), None);
}

#[test]
fn delete_names_the_model_and_reports_a_failure() {
    let server = serve_status("200 OK", "", "");
    ollama(&server).delete("old:1b").unwrap();
    let request = server.received();
    assert!(request.starts_with("DELETE ") && request.contains("/api/delete"));
    let body = request.split("\r\n\r\n").nth(1).unwrap();
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body, json!({ "name": "old:1b" }));
    let server = serve_status("404 Not Found", "", "{}");
    assert!(ollama(&server).delete("ghost").is_err());
}

#[test]
fn a_pull_is_whole_only_when_the_server_says_so() {
    let head = "HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n";
    let progress = "{\"status\":\"downloading\",\"completed\":1,\"total\":2}\n";
    let mut events = 0;
    let server = serve_raw(format!("{head}{progress}{{\"status\":\"success\"}}\n"));
    ollama(&server).pull("m", |_| events += 1).unwrap();
    assert_eq!(events, 2);
    let server = serve_raw(format!("{head}{progress}"));
    let error = ollama(&server).pull("m", |_| {}).unwrap_err();
    assert_eq!(typed(&error).kind, ProviderErrorKind::Network);
    let server = serve_status("500 Oops", "", "{\"status\":\"success\"}\n");
    assert!(ollama(&server).pull("m", |_| {}).is_err());
}

#[test]
fn a_server_that_is_not_running_is_named_in_the_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let stopped = Ollama {
        base: Connection::new(url, Reach::Local),
    };
    let error = stopped.installed().unwrap_err();
    assert_eq!(error.to_string(), "is the ollama server running?");
    assert_eq!(typed(&error).kind, ProviderErrorKind::Network);
}
