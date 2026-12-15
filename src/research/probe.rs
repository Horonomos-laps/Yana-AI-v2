use super::load;
use std::net::ToSocketAddrs;

fn public_https_host(source: &str) -> Result<String, String> {
    // Read the URL with the same parser rules the client uses, and refuse the
    // spellings different parsers disagree on (credentials, a backslash before
    // an `@`, whitespace) instead of hoping a DNS lookup of the odd host fails.
    let url = url::Url::parse(source).map_err(|error| format!("invalid source URL: {error}"))?;
    if url.scheme() != "https" {
        return Err("probe accepts https sources only".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("source URL must not contain credentials".into());
    }
    if source.contains('\\') || source.chars().any(char::is_whitespace) {
        return Err(
            "source URL contains characters that different parsers read differently".into(),
        );
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let (host, addresses): (String, Vec<std::net::IpAddr>) = match url.host() {
        Some(url::Host::Ipv4(ip)) => (ip.to_string(), vec![ip.into()]),
        Some(url::Host::Ipv6(ip)) => (ip.to_string(), vec![ip.into()]),
        Some(url::Host::Domain(name)) => {
            let resolved: Vec<_> = (name, port)
                .to_socket_addrs()
                .map_err(|error| format!("DNS resolution failed for '{name}': {error}"))?
                .map(|address| address.ip())
                .collect();
            (name.to_string(), resolved)
        }
        None => return Err("source host cannot be empty".into()),
    };
    if addresses.is_empty() {
        return Err(format!("DNS returned no addresses for '{host}'"));
    }
    if addresses
        .iter()
        .any(|address| crate::design::is_private_ip(*address))
    {
        return Err(format!(
            "source host '{host}' resolves to a private or internal address"
        ));
    }
    Ok(host)
}

pub(super) fn cmd_probe(prefix: &str) -> Result<(), String> {
    let store = load()?;
    let matches: Vec<_> = store
        .records
        .iter()
        .filter(|record| record.id.starts_with(prefix))
        .collect();
    if matches.len() != 1 {
        return Err(format!(
            "expected one research record matching '{prefix}', found {}",
            matches.len()
        ));
    }
    let record = matches[0];
    let host = public_https_host(&record.source)?;
    // Redirects are deliberately disabled: every destination would require a
    // fresh DNS/private-address check before contacting it.
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_connect(Some(std::time::Duration::from_secs(10)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(15)))
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let response = agent
        .head(&record.source)
        .header("User-Agent", "yana-rt research-probe")
        .call()
        .map_err(|error| format!("source probe failed for '{host}': {error}"))?;
    let status = response.status().as_u16();
    println!("source reachable: HTTP {status}\n  host: {host}\n  claim freshness unchanged — re-review the claim before changing observed_at");
    Ok(())
}

#[cfg(test)]
mod tests;
