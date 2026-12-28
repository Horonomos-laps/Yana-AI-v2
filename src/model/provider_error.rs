//! Provider failure classes and credential-safe diagnostics.

use super::catalog::find_provider;
use std::fmt;
use std::time::Duration;

/// Longest server-directed credential cooldown.
pub(super) const MAX_RETRY_AFTER: Duration = Duration::from_secs(3600);

const QUOTA_MARKERS: [&str; 4] = [
    "insufficient_quota",
    "credit balance is too low",
    "exceeded your current quota",
    "billing",
];
/// Bodies that say the key itself is bad even though the status is 400
/// (Gemini answers an invalid key with 400 and this text).
const BAD_KEY_MARKERS: [&str; 2] = ["api key not valid", "api_key_invalid"];
const CONTEXT_MARKERS: [&str; 5] = [
    "context_length_exceeded",
    "maximum context length",
    "prompt is too long",
    "exceeds the maximum number of tokens",
    "too many tokens",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderErrorKind {
    RateLimited,
    QuotaExhausted,
    ContextOverflow,
    Auth,
    Overloaded,
    ServerError,
    Timeout,
    Network,
    ModelNotFound,
    BadRequest,
    Unknown,
}

/// What a caller may do about an error. Advice only: the router decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryHint {
    pub retry_same: bool,
    pub rotate_credential: bool,
    pub fallback_provider: bool,
}

impl ProviderErrorKind {
    /// Fixed user-facing guidance. Provider responses only affect classification.
    pub fn guidance(self) -> &'static str {
        use ProviderErrorKind::*;
        match self {
            RateLimited => "The request limit was reached, so wait before trying again.",
            QuotaExhausted => "The provider quota is exhausted, so check your usage and billing limits.",
            ContextOverflow => "The input exceeds the model's context window, so shorten the prompt or choose a model with more context.",
            Auth => "The provider rejected access, so check the API key and its permissions.",
            Overloaded => "The provider is busy, so retry later or try another provider.",
            ServerError => "The provider had a server error, so retry later or check its status.",
            Timeout => "The request timed out, so retry or check your connection.",
            Network => "The provider could not be reached, so check your connection and endpoint.",
            ModelNotFound => "The model is unavailable, so check its ID and your account's access.",
            BadRequest => "The request was rejected, so check the model settings and input.",
            Unknown => "The request failed for an unrecognized reason, so check the provider status and configuration.",
        }
    }

    pub fn hint(self) -> RecoveryHint {
        use ProviderErrorKind::*;
        let (retry_same, rotate_credential, fallback_provider) = match self {
            RateLimited => (true, true, true),
            QuotaExhausted | Auth => (false, true, true),
            Overloaded | ServerError | Timeout | Network => (true, false, true),
            ModelNotFound => (false, false, true),
            ContextOverflow | BadRequest => (false, false, false),
            Unknown => (true, false, false),
        };
        RecoveryHint {
            retry_same,
            rotate_credential,
            fallback_provider,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProviderError {
    pub kind: ProviderErrorKind,
    pub status: Option<u16>,
    provider: Option<&'static str>,
    retry_after: Option<Duration>,
}

impl ProviderError {
    /// Use the response body only to classify the failure. Providers can
    /// echo arbitrary credentials, including ones with no known prefix.
    pub fn from_http(
        provider: &str,
        status: u16,
        body: &str,
        retry_after: Option<Duration>,
    ) -> Self {
        Self {
            kind: classify_http(status, body),
            status: Some(status),
            provider: find_provider(provider).map(|entry| entry.id),
            retry_after: retry_after.map(|pause| pause.min(MAX_RETRY_AFTER)),
        }
    }

    /// Classify a transport failure without retaining the URL or error text.
    pub fn from_transport(provider: &str, error: &ureq::Error) -> Self {
        Self {
            kind: classify_transport(error),
            status: None,
            provider: find_provider(provider).map(|entry| entry.id),
            retry_after: None,
        }
    }

    pub fn retry_after(&self) -> Option<Duration> {
        self.retry_after
    }

    /// Copy only the typed, safe fields. Unknown error chains may contain keys.
    pub(super) fn safe_error(error: &anyhow::Error, fallback: &'static str) -> anyhow::Error {
        match error.downcast_ref::<Self>() {
            Some(typed) => anyhow::Error::new(typed.clone()),
            None => anyhow::anyhow!(fallback),
        }
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let provider = self.provider.unwrap_or("provider");
        match self.status {
            Some(status) => write!(f, "{provider} error ({status}): {:?}", self.kind)?,
            None => write!(f, "{provider} request failed: {:?}", self.kind)?,
        };
        write!(f, ". {}", self.kind.guidance())
    }
}

impl std::error::Error for ProviderError {}

/// Read a whole-second Retry-After value. HTTP-date form is unsupported.
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    let seconds: u64 = value.trim().parse().ok()?;
    Some(Duration::from_secs(seconds).min(MAX_RETRY_AFTER))
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn classify_http(status: u16, body: &str) -> ProviderErrorKind {
    use ProviderErrorKind::*;
    let body = body.to_ascii_lowercase();
    if matches!(status, 400 | 402 | 429) && contains_any(&body, &QUOTA_MARKERS) {
        return QuotaExhausted;
    }
    if matches!(status, 400 | 413 | 422) && contains_any(&body, &CONTEXT_MARKERS) {
        return ContextOverflow;
    }
    if status == 400 && contains_any(&body, &BAD_KEY_MARKERS) {
        return Auth;
    }
    match status {
        402 => QuotaExhausted,
        408 => Timeout,
        429 => RateLimited,
        401 | 403 => Auth,
        404 if body.contains("model") => ModelNotFound,
        503 | 529 => Overloaded,
        500..=599 => ServerError,
        400..=499 => BadRequest,
        _ => Unknown,
    }
}

fn classify_transport(error: &ureq::Error) -> ProviderErrorKind {
    match error {
        ureq::Error::Timeout(_) => ProviderErrorKind::Timeout,
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            ProviderErrorKind::Network
        }
        _ => ProviderErrorKind::Unknown,
    }
}

#[cfg(test)]
mod tests;
