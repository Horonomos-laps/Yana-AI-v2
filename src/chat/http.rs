//! Where a request may go and how long it may take.
//!
//! No redirect is followed, so a key never reaches another address. A local provider is
//! contacted directly, never through a proxy from the environment, and only on this machine.

use super::failure::{http_failure, transport_failure};
use crate::capability::egress::{check_public_https, parse_https, system_resolver};
use anyhow::{anyhow, bail, Result};
use std::time::Duration;
use ureq::http::{HeaderValue, Response};
use ureq::{Agent, Body};
use url::{Host, Url};

const CONNECT: Duration = Duration::from_secs(10);

/// Who chose the address, and so what must hold for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// This machine only.
    Local,
    /// An address written in this program. HTTPS; the certificate proves who answers.
    BuiltIn,
    /// An address a person entered. HTTPS, and never an internal or reserved address.
    Entered,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    /// Until the response starts.
    pub(super) response: Option<Duration>,
    /// Between two pieces of the response: a stream that goes silent ends here.
    pub(super) silence: Duration,
    /// For the whole response.
    pub(super) total: Option<Duration>,
}

const REMOTE: Limits = Limits {
    response: Some(Duration::from_secs(90)),
    silence: Duration::from_secs(90),
    total: Some(Duration::from_secs(300)),
};

/// A model on this machine can need minutes before its first word, so only silence counts.
const LOCAL: Limits = Limits {
    response: None,
    silence: Duration::from_secs(15 * 60),
    total: None,
};

#[derive(Debug, Clone)]
pub(super) struct Connection {
    url: String,
    reach: Reach,
    limits: Limits,
}

pub(super) type Header = (&'static str, HeaderValue);

impl Connection {
    pub(super) fn new(url: impl Into<String>, reach: Reach) -> Self {
        let limits = if reach == Reach::Local { LOCAL } else { REMOTE };
        Self {
            url: url.into(),
            reach,
            limits,
        }
    }

    /// An address a person entered: this machine, or HTTPS to a public one.
    pub(super) fn entered(url: &str) -> Result<Self> {
        let parsed = Url::parse(url).map_err(|_| anyhow!("the provider address is not a URL"))?;
        if parsed.query().is_some() || parsed.fragment().is_some() {
            bail!("the provider address must not contain '?' or '#'");
        }
        if is_this_machine(&parsed) {
            return Ok(Self::new(parsed, Reach::Local));
        }
        Ok(Self::new(parse_https(url)?, Reach::Entered))
    }

    pub(super) fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    pub(super) fn reach(&self) -> Reach {
        self.reach
    }

    /// The same provider at another address of the same server.
    pub(super) fn at(&self, url: String) -> Self {
        Self {
            url,
            ..self.clone()
        }
    }

    pub(super) fn url(&self) -> &str {
        &self.url
    }

    /// A successful response, or a classified error.
    pub(super) fn get(&self, provider: &str, headers: &[Header]) -> Result<Response<Body>> {
        let mut request = self.agent()?.get(&self.url);
        for (name, value) in headers {
            request = request.header(*name, value.clone());
        }
        self.accept(provider, request.call())
    }

    pub(super) fn post(
        &self,
        provider: &str,
        headers: &[Header],
        body: &serde_json::Value,
    ) -> Result<Response<Body>> {
        let mut request = self.agent()?.post(&self.url);
        for (name, value) in headers {
            request = request.header(*name, value.clone());
        }
        self.accept(provider, request.send_json(body))
    }

    pub(super) fn delete(&self, provider: &str, body: &serde_json::Value) -> Result<()> {
        let request = self.agent()?.delete(&self.url).force_send_body();
        self.accept(provider, request.send_json(body)).map(|_| ())
    }

    fn accept(
        &self,
        provider: &str,
        sent: Result<Response<Body>, ureq::Error>,
    ) -> Result<Response<Body>> {
        let mut response = sent.map_err(|error| self.unanswered(provider, &error))?;
        if response.status().is_success() {
            return Ok(response);
        }
        Err(http_failure(provider, &mut response))
    }

    /// For a server on this machine, no answer usually means that nobody started it.
    fn unanswered(&self, provider: &str, error: &ureq::Error) -> anyhow::Error {
        let failure = transport_failure(provider, error);
        let refused = matches!(error, ureq::Error::Io(_) | ureq::Error::ConnectionFailed);
        if self.reach == Reach::Local && refused {
            return failure.context(format!("is the {provider} server running?"));
        }
        failure
    }

    /// Checked for every request, not only when the address was entered.
    fn agent(&self) -> Result<Agent> {
        match self.reach {
            Reach::Local if !Url::parse(&self.url).is_ok_and(|url| is_this_machine(&url)) => {
                bail!("a local provider must be on this machine")
            }
            Reach::Entered => {
                check_public_https(&self.url, &system_resolver)?;
            }
            Reach::Local | Reach::BuiltIn => {}
        }
        let config = Agent::config_builder()
            .https_only(self.reach != Reach::Local)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(CONNECT))
            .timeout_recv_response(self.limits.response)
            .timeout_recv_body(self.limits.total)
            .timeout_per_read(Some(self.limits.silence))
            .timeout_per_write(Some(self.limits.silence));
        // A proxy looks names up itself, which would undo the checks above. For a built-in
        // address it only forwards the encrypted connection.
        let config = match self.reach {
            Reach::BuiltIn => config,
            Reach::Local | Reach::Entered => config.proxy(None),
        };
        Ok(Agent::new_with_config(config.build()))
    }
}

/// A loopback address over HTTP or HTTPS, without credentials. The host is compared as a host:
/// `127.0.0.1.example.com` and `localhost@example.com` are other machines.
fn is_this_machine(url: &Url) -> bool {
    let loopback = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name == "localhost",
        None => false,
    };
    let plain = url.username().is_empty() && url.password().is_none();
    loopback && plain && matches!(url.scheme(), "http" | "https")
}

/// The key as a header that is masked wherever it is printed.
pub(super) fn secret(value: &str) -> Result<HeaderValue> {
    let mut header = HeaderValue::from_str(value)
        .map_err(|_| anyhow!("the API key contains characters that cannot be sent"))?;
    header.set_sensitive(true);
    Ok(header)
}

#[cfg(test)]
mod tests;
