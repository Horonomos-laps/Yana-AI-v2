use anyhow::Result;
use clap::Subcommand;
use std::collections::HashMap;
use std::path::Path;

use tokens::{extract_css, extract_tokens, print_tokens, tokens_to_markdown};

mod fetch;
mod tokens;

const DESIGN_DIR: &str = ".yana-ai/design";
const DESIGN_FILE: &str = "design-context.json";

// ── CLI ───────────────────────────────────────────────────────────────────────

#[derive(Subcommand, Debug)]
pub enum DesignAction {
    /// Extract design tokens from URL or local CSS/HTML file
    Extract {
        source: String,
        #[arg(long, default_value = ".")]
        target: String,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        quiet: bool,
    },
    /// Show extracted design context
    Show {
        #[arg(long, default_value = ".")]
        target: String,
        #[arg(long)]
        json: bool,
    },
    /// Generate DESIGN.md from extracted tokens
    Init {
        #[arg(long, default_value = ".")]
        target: String,
        #[arg(long, value_name = "FILE")]
        out: Option<String>,
    },
}

pub fn dispatch(action: DesignAction) {
    let result = match action {
        DesignAction::Extract {
            source,
            target,
            json,
            quiet,
        } => cmd_extract(&source, &target, json, quiet),
        DesignAction::Show { target, json } => cmd_show(&target, json),
        DesignAction::Init { target, out } => cmd_init(&target, out.as_deref()),
    };
    if let Err(e) = result {
        eprintln!("[design] error: {e}");
        std::process::exit(1);
    }
}

// ── Extract ───────────────────────────────────────────────────────────────────

fn cmd_extract(source: &str, target: &str, as_json: bool, quiet: bool) -> Result<()> {
    validate_relative_path(target, "--target")?;
    if !quiet {
        eprintln!("[design] fetching {}…", source);
    }

    let html = fetch_source(source)?;
    let css = extract_css(&html);
    let tokens = extract_tokens(&css, &html);

    let dir = Path::new(target).join(DESIGN_DIR);
    std::fs::create_dir_all(&dir)?;
    let out = dir.join(DESIGN_FILE);
    std::fs::write(&out, serde_json::to_string_pretty(&tokens)?)?;

    if as_json {
        println!("{}", serde_json::to_string_pretty(&tokens)?);
    } else {
        print_tokens(&tokens);
        if !quiet {
            eprintln!("\n[design] saved → {}", out.display());
        }
    }
    Ok(())
}

fn cmd_show(target: &str, as_json: bool) -> Result<()> {
    validate_relative_path(target, "--target")?;
    let path = Path::new(target).join(DESIGN_DIR).join(DESIGN_FILE);
    let s = std::fs::read_to_string(&path)
        .map_err(|_| anyhow::anyhow!("No design context. Run: yana-rt design extract <url>"))?;
    let tokens: DesignTokens = serde_json::from_str(&s)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&tokens)?);
    } else {
        print_tokens(&tokens);
    }
    Ok(())
}

fn cmd_init(target: &str, out_path: Option<&str>) -> Result<()> {
    validate_relative_path(target, "--target")?;
    let path = Path::new(target).join(DESIGN_DIR).join(DESIGN_FILE);
    let s = std::fs::read_to_string(&path).map_err(|_| {
        anyhow::anyhow!("No design context. Run: yana-rt design extract <url> first")
    })?;
    let tokens: DesignTokens = serde_json::from_str(&s)?;
    let md = tokens_to_markdown(&tokens);
    let dest = out_path.unwrap_or("DESIGN.md");
    validate_relative_path(dest, "--out")?;
    std::fs::write(dest, &md)?;
    println!("[design] DESIGN.md → {}", dest);
    Ok(())
}

// ── Security helpers ──────────────────────────────────────────────────────────

fn validate_relative_path(path: &str, label: &str) -> Result<()> {
    let p = Path::new(path);
    if p.is_absolute() {
        anyhow::bail!("{} must be a relative path, got: '{}'", label, path);
    }
    for component in p.components() {
        if matches!(component, std::path::Component::ParentDir) {
            anyhow::bail!("{} must not contain '..': '{}'", label, path);
        }
    }
    Ok(())
}

/// BUG FIX (Workstream A stabilization doc, Section 15-21 — SSRF network
/// caller inventory): this is a second, independent SSRF guard from
/// `core/hooks/tool-validator.sh`'s WebFetch guard (that one gates Claude
/// Code's own WebFetch tool; this one gates `yana-rt design extract
/// <url>`, a real, separately-reachable user-controlled-URL fetch this
/// crate makes on its own). It had the exact same CGNAT gap
/// tool-validator.sh's own audit trail already found and fixed in the
/// OTHER guard, never ported here: `Ipv4Addr::is_private()` covers
/// RFC1918 (10/8, 172.16/12, 192.168/16) but NOT RFC6598 Carrier-Grade
/// NAT / Shared Address Space (100.64.0.0/10) -- where Alibaba Cloud's
/// metadata endpoint (100.100.100.200) lives. Reproduced live before
/// fixing: `is_private_ip("100.100.100.200".parse().unwrap())` returned
/// `false` on the pre-fix code. The IPv6 side was thinner still -- only
/// loopback/unspecified, no unique-local (fc00::/7) or link-local
/// (fe80::/10) equivalent, and no IPv4-mapped-address unwrapping (an
/// attacker-supplied `::ffff:100.100.100.200` would resolve, classify as
/// "not loopback, not unspecified", and pass straight through).
pub(crate) fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => is_private_ipv4(v4),
        std::net::IpAddr::V6(v6) => {
            if let Some(embedded) = embedded_ipv4(v6) {
                return is_private_ipv4(embedded);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local_v6(v6)
                || is_link_local_v6(v6)
                || is_ipv4_compatible_v6(v6)
                || is_teredo_v6(v6)
        }
    }
}

/// The IPv4 address an IPv6 address stands for when it is a transition form
/// that is routed to that IPv4 address: IPv4-mapped `::ffff:a.b.c.d`, NAT64
/// `64:ff9b::a.b.c.d` (RFC 6052) and 6to4 `2002:aabb:ccdd::/48` (RFC 3056).
/// Judging these by the embedded address stops `[64:ff9b::a9fe:a9fe]` from
/// reaching the cloud metadata address 169.254.169.254.
fn embedded_ipv4(v6: std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    let seg = v6.segments();
    let o = v6.octets();
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return Some(mapped);
    }
    if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return Some(std::net::Ipv4Addr::new(o[12], o[13], o[14], o[15]));
    }
    if seg[0] == 0x2002 {
        return Some(std::net::Ipv4Addr::new(o[2], o[3], o[4], o[5]));
    }
    None
}

/// ::/96, the deprecated IPv4-compatible form (`::a.b.c.d`): no legitimate
/// host is reached this way today, so it is refused outright.
fn is_ipv4_compatible_v6(v6: std::net::Ipv6Addr) -> bool {
    v6.segments()[..6] == [0; 6]
}

/// 2001::/32 (Teredo tunnelling): the address hides a relay and a client
/// IPv4 address, and ordinary sites are not served from it.
fn is_teredo_v6(v6: std::net::Ipv6Addr) -> bool {
    let seg = v6.segments();
    seg[0] == 0x2001 && seg[1] == 0
}

fn is_private_ipv4(v4: std::net::Ipv4Addr) -> bool {
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_multicast()
        || v4.is_broadcast()
        || is_cgnat_v4(v4)
        || is_special_purpose_v4(v4)
}

/// Special-purpose IPv4 blocks that are never a public site: 192.0.0.0/24
/// (IETF protocol assignments, which held an Oracle Cloud metadata address),
/// 198.18.0.0/15 (benchmarking, used by some overlay networks), 240.0.0.0/4
/// (reserved), the three TEST-NET documentation ranges and 192.88.99.0/24.
fn is_special_purpose_v4(v4: std::net::Ipv4Addr) -> bool {
    let o = v4.octets();
    (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] & 0b1111_1110) == 18)
        || o[0] >= 240
        || (o[0] == 192 && o[1] == 0 && o[2] == 2)
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        || (o[0] == 192 && o[1] == 88 && o[2] == 99)
}

/// 100.64.0.0/10 (RFC 6598) -- checked via raw octets rather than a
/// stdlib helper: `Ipv4Addr` has no built-in CGNAT classification, and a
/// manual bitmask keeps this independent of any particular Rust stdlib
/// version.
fn is_cgnat_v4(v4: std::net::Ipv4Addr) -> bool {
    let octets = v4.octets();
    octets[0] == 100 && (octets[1] & 0b1100_0000) == 0b0100_0000
}

/// fc00::/7 (RFC 4193 Unique Local Address).
fn is_unique_local_v6(v6: std::net::Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

/// fe80::/10 (link-local).
fn is_link_local_v6(v6: std::net::Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

// ── Fetch ─────────────────────────────────────────────────────────────────────

fn fetch_source(source: &str) -> Result<String> {
    if source.starts_with("http://") || source.starts_with("https://") {
        fetch::fetch_url(source)
    } else {
        // Local file — must stay within project (no absolute paths, no ..)
        validate_relative_path(source, "source")?;
        Ok(std::fs::read_to_string(source)?)
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize, Default)]
pub struct DesignTokens {
    pub source: String,
    pub colors: Vec<String>,
    pub fonts: Vec<String>,
    pub font_sizes: Vec<String>,
    pub spacing: Vec<String>,
    pub border_radius: Vec<String>,
    pub shadows: Vec<String>,
    pub css_vars: HashMap<String, String>,
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ip_tests;
