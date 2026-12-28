//! Errors of the connections. A provider's own words are used to classify a failure and are
//! never repeated: a provider can echo a key back.

use crate::model::provider_error::{parse_retry_after, ProviderError};
use anyhow::{anyhow, Error};
use std::io::Read;
use ureq::http::Response;
use ureq::Body;

/// How much of a failed response is read to classify it.
const MAX_ERROR_BYTES: u64 = 16 * 1024;

/// A response with a status that is not a success.
pub(super) fn http_failure(provider: &str, response: &mut Response<Body>) -> Error {
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(parse_retry_after);
    let mut body = Vec::new();
    // What could be read is enough: the status alone already classifies most failures.
    let _ = response
        .body_mut()
        .as_reader()
        .take(MAX_ERROR_BYTES)
        .read_to_end(&mut body);
    Error::new(ProviderError::from_http(
        provider,
        response.status().as_u16(),
        &String::from_utf8_lossy(&body),
        retry_after,
    ))
}

/// No response, or a connection that broke while the response was read.
pub(super) fn transport_failure(provider: &str, error: &ureq::Error) -> Error {
    Error::new(ProviderError::from_transport(provider, error))
}

/// An error event inside a stream that had started with a success. `status` is the one the
/// provider documents for it, or 200 when it names none.
pub(super) fn event_failure(provider: &str, status: u16, event: &serde_json::Value) -> Error {
    let detail = event.to_string();
    Error::new(ProviderError::from_http(provider, status, &detail, None))
        .context("the provider reported an error in the middle of the answer")
}

/// The stream ended before the provider said the answer was complete.
pub(super) fn cut_off(provider: &str) -> Error {
    let ended = ureq::Error::Io(std::io::ErrorKind::UnexpectedEof.into());
    transport_failure(provider, &ended).context("the answer stopped before it was complete")
}

/// The provider sent something its own format does not allow.
pub(super) fn damaged(provider: &str, what: &'static str) -> Error {
    Error::new(ProviderError::from_http(provider, 200, "", None)).context(what)
}

/// Asking again would end the same way, so this has no class a caller would retry on.
pub(super) fn refused(what: &'static str) -> Error {
    anyhow!(what)
}

/// Some providers put the status they would have answered with into the event.
pub(super) fn coded_status(event: &serde_json::Value) -> u16 {
    event
        .pointer("/error/code")
        .and_then(serde_json::Value::as_u64)
        .and_then(|code| u16::try_from(code).ok())
        .filter(|code| (400..600).contains(code))
        .unwrap_or(200)
}
