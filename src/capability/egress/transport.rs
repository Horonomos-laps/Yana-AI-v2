//! The real network behind `Transport`.

use super::{refuse, Header, HttpReply, Transport};
use crate::capability::error::CapabilityError;
use std::net::IpAddr;
use std::time::Duration;
use ureq::http::Response;
use ureq::Body;
use url::Url;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

pub struct UreqTransport;

impl Transport for UreqTransport {
    fn get(
        &self,
        url: &Url,
        headers: &[Header],
        max_body: usize,
    ) -> Result<HttpReply, CapabilityError> {
        let host = url.host_str().unwrap_or("?");
        let mut request = agent().get(url.as_str()).header("User-Agent", "yana-rt");
        for (name, value) in headers {
            // A line break would start another header. The value may be a key: do not repeat it.
            if name.chars().chain(value.chars()).any(char::is_control) {
                return Err(refuse("a request header contains control characters"));
            }
            request = request.header(name.as_str(), value.as_str());
        }
        // Fixed texts: the library's own could quote a header.
        let response = request.call().map_err(|error| match error {
            ureq::Error::Timeout(_) => CapabilityError::Timeout {
                detail: format!("request to {host}"),
            },
            _ => CapabilityError::External {
                detail: format!("request to {host} failed (connection or protocol error)"),
            },
        })?;
        read_reply(response, host, max_body)
    }
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        // A proxy would look the name up itself, and the address check would mean nothing.
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .http_status_as_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

fn read_reply(
    mut response: Response<Body>,
    host: &str,
    max_body: usize,
) -> Result<HttpReply, CapabilityError> {
    let status = response.status().as_u16();
    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = response
        .body_mut()
        .with_config()
        .limit(max_body as u64)
        .read_to_vec()
        .map_err(|_| CapabilityError::External {
            detail: format!(
                "the response from {host} was larger than {max_body} bytes or could not be read"
            ),
        })?;
    Ok(HttpReply {
        status,
        location,
        body,
    })
}

/// The system's name lookup.
pub fn system_resolver(host: &str) -> std::io::Result<Vec<IpAddr>> {
    use std::net::ToSocketAddrs;
    Ok((host, 443u16)
        .to_socket_addrs()?
        .map(|address| address.ip())
        .collect())
}

/// These use a one-answer server on this machine. The address check would refuse it, which is
/// why they call the transport directly.
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn serve_once(head: &str, body: &[u8]) -> Url {
        let mut answer = format!(
            "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        answer.extend_from_slice(body);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(&answer);
            }
        });
        Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
    }

    #[test]
    fn a_redirect_is_reported_and_not_followed() {
        let url = serve_once("302 Found\r\nLocation: http://169.254.169.254/x", b"");
        let reply = UreqTransport.get(&url, &[], 1000).unwrap();
        assert_eq!(reply.status, 302);
        assert_eq!(reply.location.as_deref(), Some("http://169.254.169.254/x"));
    }

    #[test]
    fn a_body_over_the_limit_is_an_error_and_one_within_it_is_read() {
        let error = UreqTransport
            .get(&serve_once("200 OK", &[b'a'; 5000]), &[], 100)
            .unwrap_err();
        assert!(
            matches!(error, CapabilityError::External { .. }),
            "{error:?}"
        );
        assert!(
            error.to_string().contains("larger than 100 bytes"),
            "{error}"
        );
        let reply = UreqTransport.get(&serve_once("200 OK", &[b'b'; 50]), &[], 100);
        assert_eq!(reply.unwrap().body.len(), 50);
    }

    #[test]
    fn a_header_with_a_line_break_is_refused_and_not_repeated() {
        let bad = [(
            "Authorization".to_string(),
            "Bearer top\r\nX-Evil: 1".to_string(),
        )];
        let url = serve_once("200 OK", b"");
        let error = UreqTransport.get(&url, &bad, 100).unwrap_err().to_string();
        assert!(error.contains("control characters"), "{error}");
        assert!(!error.contains("top") && !error.contains("Evil"), "{error}");
    }
}
