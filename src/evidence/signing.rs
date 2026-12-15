//! Ed25519 signing shared by authority records and evidence receipts.
//!
//! What this gives you: a third party who holds the PUBLIC key can check that a record was
//! signed by whoever held the matching secret key, and that no byte of it changed since.
//! What it does not give you: proof that the signed statement is true, and protection from
//! a process that can read the secret key (see `docs/RECEIPT-SIGNING.md`).
//!
//! Key handling:
//! - One key per user, generated on first use, stored in the per-user state directory
//!   (never inside a project checkout) as 64 lowercase hex characters plus LF, mode 0600.
//! - The public key is written next to it in the same format (64 hex + LF).
//! - The key ID is the SHA-256 of the 32 raw public-key bytes, as lowercase hex.
//! - The secret is never printed, logged, put in an error message or `Debug` output.
//! - Verification uses `verify_strict`, which rejects small-order keys and malleable
//!   signatures.

mod storage;

use anyhow::{bail, Context, Result};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

use storage::load_or_create_in;
#[cfg(test)]
pub use storage::load_signer_from;
pub(crate) use storage::{ensure_dir, resolve_existing_prefix};
pub use storage::{public_key_path, state_dir};

pub const ALGORITHM: &str = "ed25519";
/// Environment override for the state directory; also what the tests use.
pub const STATE_DIR_ENV: &str = "YANA_STATE_DIR";

// ── hex ────────────────────────────────────────────────────────────────────

pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Strict decoder: only lowercase hex, exactly `expected_len` bytes.
pub fn from_hex(text: &str, expected_len: usize) -> Result<Vec<u8>> {
    if text.len() != expected_len * 2 {
        bail!(
            "expected {} lowercase hex characters, got {}",
            expected_len * 2,
            text.len()
        );
    }
    let mut out = Vec::with_capacity(expected_len);
    let bytes = text.as_bytes();
    // The length was checked to be even above, so there is no remainder.
    let (pairs, _) = bytes.as_chunks::<2>();
    for pair in pairs {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Ok(out)
}

fn nibble(byte: u8) -> Result<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => bail!("not lowercase hex"),
    }
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    to_hex(&sha256(bytes))
}

/// 128 random bits from the operating system, as 32 lowercase hex characters.
pub fn random_id_hex() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| anyhow::anyhow!("operating system random source failed: {error}"))?;
    Ok(to_hex(&bytes))
}

// ── canonical bytes ────────────────────────────────────────────────────────

/// Builds the exact bytes that get signed. Every field is `name:<byte length>:<bytes>` and a
/// LF, so no value, whatever it contains, can be mistaken for a different field layout.
/// The first line is a domain tag, so a signature for one record kind is never valid for
/// another.
pub struct Canonical(Vec<u8>);

impl Canonical {
    pub fn new(domain: &str) -> Self {
        let mut bytes = Vec::with_capacity(256);
        bytes.extend_from_slice(domain.as_bytes());
        bytes.push(b'\n');
        Self(bytes)
    }

    pub fn text(mut self, name: &str, value: &str) -> Self {
        debug_assert!(name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
        self.0
            .extend_from_slice(format!("{name}:{}:", value.len()).as_bytes());
        self.0.extend_from_slice(value.as_bytes());
        self.0.push(b'\n');
        self
    }

    pub fn optional(mut self, name: &str, value: Option<&str>) -> Self {
        match value {
            Some(value) => self.text(name, value),
            None => {
                self.0.extend_from_slice(format!("{name}:-\n").as_bytes());
                self
            }
        }
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }
}

/// Canonical form of an argument vector: each argument is its length as a big-endian u64,
/// then its bytes. `["a b"]` and `["a", "b"]` therefore hash differently.
pub fn canonical_argv(args: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for arg in args {
        out.extend_from_slice(&(arg.len() as u64).to_be_bytes());
        out.extend_from_slice(arg.as_bytes());
    }
    out
}

// ── keys ───────────────────────────────────────────────────────────────────

pub struct Signer {
    key: SigningKey,
    key_id: String,
}

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Signer {{ key_id: {} }}", self.key_id)
    }
}

pub fn key_id(public: &VerifyingKey) -> String {
    sha256_hex(public.as_bytes())
}

impl Signer {
    fn from_secret(secret: [u8; 32]) -> Self {
        let key = SigningKey::from_bytes(&secret);
        let key_id = key_id(&key.verifying_key());
        Self { key, key_id }
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    pub fn public_key(&self) -> VerifyingKey {
        self.key.verifying_key()
    }

    /// Signature over `message` as 128 lowercase hex characters.
    pub fn sign_hex(&self, message: &[u8]) -> String {
        to_hex(&self.key.sign(message).to_bytes())
    }
}

/// Checks `signature_hex` over `message` with `verify_strict`.
pub fn verify_hex(public: &VerifyingKey, message: &[u8], signature_hex: &str) -> Result<()> {
    let bytes =
        from_hex(signature_hex, 64).context("signature is not 128 lowercase hex characters")?;
    let array: [u8; 64] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("signature has the wrong length"))?;
    let signature = Signature::from_bytes(&array);
    public
        .verify_strict(message, &signature)
        .map_err(|_| anyhow::anyhow!("signature does not match"))
}

/// Reads a public key file: exactly 64 lowercase hex characters and one LF.
pub fn read_public_key_file(path: &Path) -> Result<VerifyingKey> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("cannot read public key {}", path.display()))?;
    let Some(hex) = text.strip_suffix('\n') else {
        bail!("public key {} must end with a single LF", path.display());
    };
    let bytes =
        from_hex(hex, 32).with_context(|| format!("public key {} is malformed", path.display()))?;
    let array: [u8; 32] = bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("public key has the wrong length"))?;
    VerifyingKey::from_bytes(&array)
        .map_err(|_| anyhow::anyhow!("public key {} is not a valid Ed25519 point", path.display()))
}

pub fn public_key_text(public: &VerifyingKey) -> String {
    format!("{}\n", to_hex(public.as_bytes()))
}

/// Loads the signing key, creating it on first use.
pub fn load_or_create_signer() -> Result<Signer> {
    let dir = state_dir()?;
    ensure_dir(&dir)?;
    load_or_create_in(&dir)
}

#[cfg(test)]
mod tests;
