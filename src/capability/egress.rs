//! Requests to the public internet, over HTTPS only.
//!
//! Every address a request would go to is checked first, and redirects are followed here, one at
//! a time, each checked before it is contacted. The sending is behind a trait, so tests use a
//! fake and open no connection to the outside.
//!
//! Known and accepted: the name is looked up here and again by the client when it connects, so
//! a DNS answer that changes in between is not caught.

mod transport;

pub use transport::{system_resolver, UreqTransport};

use super::error::CapabilityError;
use crate::design::is_private_ip;
use std::net::{IpAddr, Ipv6Addr};
use url::{Host, Url};

/// Most redirects followed for one request.
pub const MAX_HOPS: usize = 5;
const REDIRECTS: [u16; 5] = [301, 302, 303, 307, 308];

pub type Resolver<'a> = &'a dyn Fn(&str) -> std::io::Result<Vec<IpAddr>>;
pub type Header = (String, String);

#[derive(Debug, Clone)]
pub struct HttpReply {
    pub status: u16,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

pub trait Transport {
    /// One GET. Redirects are reported, not followed. A body over `max_body` bytes is an error.
    fn get(
        &self,
        url: &Url,
        headers: &[Header],
        max_body: usize,
    ) -> Result<HttpReply, CapabilityError>;
}

fn refuse(detail: impl Into<String>) -> CapabilityError {
    CapabilityError::InvalidInput {
        detail: detail.into(),
    }
}

/// An `https` URL with a host and without credentials. Says nothing about where the host is;
/// no name is looked up.
pub fn parse_https(raw: &str) -> Result<Url, CapabilityError> {
    let url = Url::parse(raw).map_err(|error| refuse(format!("not a valid URL: {error}")))?;
    if url.scheme() != "https" {
        return Err(refuse(format!(
            "scheme '{}' is not allowed; only https",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(refuse("credentials embedded in the URL are not allowed"));
    }
    if url.host().is_none() {
        return Err(refuse("URL has no host"));
    }
    Ok(url)
}

/// `parse_https`, and the host is not this machine and does not lead to any internal or reserved
/// address. One internal address among several is enough to refuse.
pub fn check_public_https(raw: &str, resolve: Resolver<'_>) -> Result<Url, CapabilityError> {
    let url = parse_https(raw)?;
    match url.host().ok_or_else(|| refuse("URL has no host"))? {
        Host::Ipv4(ip) => refuse_internal(IpAddr::V4(ip))?,
        Host::Ipv6(ip) => refuse_internal(IpAddr::V6(ip))?,
        Host::Domain(name) => check_name(name, resolve)?,
    }
    Ok(url)
}

fn check_name(name: &str, resolve: Resolver<'_>) -> Result<(), CapabilityError> {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    if name == "localhost" || name.ends_with(".localhost") {
        return Err(refuse("localhost is not allowed"));
    }
    let addresses = resolve(&name).map_err(|error| CapabilityError::External {
        detail: format!("could not resolve '{name}': {error}"),
    })?;
    if addresses.is_empty() {
        return Err(refuse(format!("'{name}' resolved to no addresses")));
    }
    addresses.into_iter().try_for_each(refuse_internal)
}

fn refuse_internal(ip: IpAddr) -> Result<(), CapabilityError> {
    let never_public = match ip {
        IpAddr::V4(v4) => v4.octets()[0] == 0,
        IpAddr::V6(v6) => is_never_public_v6(v6),
    };
    if never_public || is_private_ip(ip) {
        return Err(refuse(format!(
            "the address {ip} is internal or reserved; refusing to connect"
        )));
    }
    Ok(())
}

/// What `is_private_ip` leaves open and no public site uses: everything outside `2000::/3`, and
/// within it the protocol (`2001::/23`), documentation (`2001:db8::/32`, `3fff::/20`) and 6to4
/// (`2002::/16`) blocks.
fn is_never_public_v6(v6: Ipv6Addr) -> bool {
    let part = v6.segments();
    (part[0] & 0xe000) != 0x2000
        || (part[0] == 0x2001 && (part[1] < 0x0200 || part[1] == 0x0db8))
        || part[0] == 0x2002
        || (part[0] == 0x3fff && part[1] < 0x1000)
}

/// GET `start`, following redirects. `headers` (an API key, for example) go only to the scheme,
/// host and port of `start`: a redirect to any other place is followed without them.
pub fn get_checked(
    transport: &dyn Transport,
    resolve: Resolver<'_>,
    start: &str,
    headers: &[Header],
    max_body: usize,
) -> Result<HttpReply, CapabilityError> {
    let mut url = check_public_https(start, resolve)?;
    let origin = url.origin();
    for hop in 0..=MAX_HOPS {
        let same_place = url.origin() == origin;
        let reply = transport.get(&url, if same_place { headers } else { &[] }, max_body)?;
        let location = reply.location.as_deref();
        let Some(location) = location.filter(|_| REDIRECTS.contains(&reply.status)) else {
            return Ok(reply);
        };
        if hop == MAX_HOPS {
            break;
        }
        let next = url
            .join(location)
            .map_err(|error| refuse(format!("bad redirect target: {error}")))?;
        url = check_public_https(next.as_str(), resolve)?;
    }
    Err(refuse(format!("more than {MAX_HOPS} redirects")))
}

#[cfg(test)]
mod address_tests;
#[cfg(test)]
mod redirect_tests;
