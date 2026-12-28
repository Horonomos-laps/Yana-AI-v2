//! Reading a response within limits: a streamed answer event by event, or a small one whole.

use super::failure::{damaged, refused, transport_failure};
use anyhow::Result;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use ureq::http::Response;
use ureq::Body;

/// One line. A whole tool call can arrive as a single one.
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// Everything a provider sends for one answer, including what is skipped.
const MAX_STREAM_BYTES: usize = 32 * 1024 * 1024;
/// A response read whole, such as a list of models.
const MAX_DOCUMENT_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    More,
    /// The event was the last one.
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    /// By `[DONE]` or a last event.
    Announced,
    /// The connection closed. Whether that was the end is for the caller to decide.
    Closed,
}

/// The lines of a response, each complete and within the limits.
pub(super) struct Lines<'a, R: Read> {
    provider: &'a str,
    reader: BufReader<R>,
    left: usize,
}

impl<'a, R: Read> Lines<'a, R> {
    /// `limit` is for all lines together.
    pub(super) fn new(provider: &'a str, reader: R, limit: usize) -> Self {
        Self {
            provider,
            reader: BufReader::new(reader),
            left: limit,
        }
    }

    pub(super) fn next(&mut self) -> Result<Option<String>> {
        let mut line = Vec::new();
        let read = (&mut self.reader)
            .take(MAX_LINE_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)
            .map_err(|error| transport_failure(self.provider, &ureq::Error::from(error)))?;
        if read == 0 {
            return Ok(None);
        }
        if read > MAX_LINE_BYTES || read > self.left {
            return Err(refused("the provider sent more than the allowed amount"));
        }
        self.left -= read;
        String::from_utf8(line)
            .map(Some)
            .map_err(|_| damaged(self.provider, "the provider sent text that is not UTF-8"))
    }
}

/// Every `data:` payload of a Server-Sent-Events stream as JSON. A payload that is not JSON is
/// an error: skipping it would leave a hole in the answer.
pub(super) fn read_events(
    provider: &str,
    reader: impl Read,
    mut on_event: impl FnMut(&Value) -> Result<Flow>,
) -> Result<End> {
    let mut lines = Lines::new(provider, reader, MAX_STREAM_BYTES);
    while let Some(line) = lines.next()? {
        let payload = line.strip_prefix("data:").unwrap_or("").trim();
        if payload.is_empty() {
            continue;
        }
        if payload == "[DONE]" {
            return Ok(End::Announced);
        }
        let event = serde_json::from_str(payload)
            .map_err(|_| damaged(provider, "the provider sent an event that is not valid"))?;
        if on_event(&event)? == Flow::Done {
            return Ok(End::Announced);
        }
    }
    Ok(End::Closed)
}

/// A response that is one JSON document.
pub(super) fn read_document(provider: &str, response: Response<Body>) -> Result<Value> {
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_DOCUMENT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| transport_failure(provider, &ureq::Error::from(error)))?;
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(refused("the provider sent more than the allowed amount"));
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        damaged(
            provider,
            "the provider sent a document that is not valid JSON",
        )
    })
}

#[cfg(test)]
mod tests;
