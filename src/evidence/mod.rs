//! evidence — provenance for the Truth Gate.
//!
//! The hole this closes
//! --------------------
//! Truth Gate says: no "done / tests passed" without evidence. But it trusts
//! the *shape* of the text — an agent can type a block that looks like
//! `git diff` output and the gate believes it. Evidence was never tied to a
//! command that actually ran.
//!
//! The fix: the runtime (not the model) executes the command and signs a receipt
//! about it with an Ed25519 key kept in the per-user state directory. The receipt
//! is appended to the output as one line (v2):
//!
//! ```text
//! YANA-EVIDENCE v2 ed25519 <key_id> <exit> <output_sha256> <argv_sha256> <time> <id> <sig>
//! ```
//!
//! Anyone holding the PUBLIC key can run `evidence verify --public-key <file>`
//! and learn that the receipt was signed by that key and that the output, exit
//! status and argv hash were not changed afterwards. Nobody needs the secret.
//!
//! Version 1 receipts (`YANA-EVIDENCE v1 ...`, HMAC with a shared secret) are
//! legacy. They cannot be checked with a public key, so `evidence verify` reports
//! them as "legacy, not verified" instead of guessing.
//!
//! Honest scope: proves "this output, exit code and argv hash were signed by the
//! holder of this key at the stated time". Does NOT prove the command did what its
//! name implies, that the clock was right, or that the key was not used by someone
//! else on the same account who could read it. See `docs/RECEIPT-SIGNING.md`.

// `git_measure` (diff statistics for the Truth Gate) stays in the original repository for now:
// it needs the command-isolation helper from the `capability` module.
pub mod signing;

mod commands;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, SecondsFormat, Utc};
use clap::Subcommand;
use commands::{cmd_public_key, cmd_run, cmd_verify};
use signing::{canonical_argv, sha256_hex, Canonical, ALGORITHM};
use std::path::PathBuf;

const TAG_V1: &str = "YANA-EVIDENCE v1";
const TAG_V2: &str = "YANA-EVIDENCE v2";
const VERSION_FIELD: &str = "2";

/// Exit codes of `evidence verify`. Only 0 means authentic.
pub const EXIT_AUTHENTIC: i32 = 0;
pub const EXIT_ERROR: i32 = 1;
pub const EXIT_INVALID: i32 = 2;
pub const EXIT_LEGACY: i32 = 3;

#[derive(Subcommand)]
pub enum EvidenceAction {
    /// Run a shell command and append a signed receipt to its output.
    /// Use this instead of letting the agent narrate command results.
    Run {
        #[arg(trailing_var_arg = true, required = true)]
        command: Vec<String>,
    },
    /// Verify the trailing receipt of a command output with a PUBLIC key.
    /// Reads the output plus its receipt line from --receipt, or from stdin.
    /// Exit 0 = authentic, 2 = forged / altered / unsigned / wrong key,
    /// 3 = legacy v1 receipt (not verified), 1 = could not run the check.
    Verify {
        /// File holding the public key: 64 lowercase hex characters and one LF.
        #[arg(long)]
        public_key: PathBuf,
        /// File holding the command output followed by its receipt line.
        #[arg(long)]
        receipt: Option<PathBuf>,
    },
    /// Print this machine's public signing key (64 hex + LF) to stdout, creating the
    /// key on first use. The key ID goes to stderr. Give the stdout text to whoever
    /// should be able to verify your receipts.
    PublicKey,
}

pub fn dispatch(action: EvidenceAction) {
    let result = match action {
        EvidenceAction::Run { command } => cmd_run(&command),
        EvidenceAction::Verify {
            public_key,
            receipt,
        } => cmd_verify(&public_key, receipt.as_deref()),
        EvidenceAction::PublicKey => cmd_public_key(),
    };
    let code = result.unwrap_or_else(|error| {
        eprintln!("evidence: {error:#}");
        EXIT_ERROR
    });
    std::process::exit(code);
}

/// The fields of a v2 receipt. Built either by the signer or by the parser.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ReceiptFields {
    key_id: String,
    exit: i32,
    output_sha256: String,
    argv_sha256: String,
    time: String,
    id: String,
}

impl ReceiptFields {
    /// The exact bytes that are signed.
    fn signing_bytes(&self) -> Vec<u8> {
        Canonical::new(TAG_V2)
            .text("version", VERSION_FIELD)
            .text("algorithm", ALGORITHM)
            .text("key_id", &self.key_id)
            .text("exit", &self.exit.to_string())
            .text("output_sha256", &self.output_sha256)
            .text("argv_sha256", &self.argv_sha256)
            .text("time", &self.time)
            .text("id", &self.id)
            .finish()
    }

    /// Every field is a single token: no LF, no space, not empty.
    fn check_tokens(&self) -> Result<()> {
        let exit = self.exit.to_string();
        for (name, value) in [
            ("key_id", self.key_id.as_str()),
            ("exit", exit.as_str()),
            ("output_sha256", self.output_sha256.as_str()),
            ("argv_sha256", self.argv_sha256.as_str()),
            ("time", self.time.as_str()),
            ("id", self.id.as_str()),
        ] {
            if value.is_empty()
                || value
                    .bytes()
                    .any(|b| b == b'\n' || b == b'\r' || b == b' ' || b == b'\t')
            {
                bail!("receipt field {name} must be one token without whitespace");
            }
        }
        Ok(())
    }

    /// Field-level syntax: hex digests of the right length, an RFC 3339 UTC time, a 128-bit id.
    fn check_shapes(&self) -> Result<()> {
        for (name, value) in [
            ("key_id", &self.key_id),
            ("output_sha256", &self.output_sha256),
            ("argv_sha256", &self.argv_sha256),
        ] {
            signing::from_hex(value, 32)
                .with_context(|| format!("receipt field {name} is not a SHA-256 hex digest"))?;
        }
        signing::from_hex(&self.id, 16)
            .context("receipt field id is not 128 bits of lowercase hex")?;
        let parsed =
            DateTime::parse_from_rfc3339(&self.time).context("receipt time is not RFC 3339")?;
        if !self.time.ends_with('Z') || parsed.offset().local_minus_utc() != 0 {
            bail!("receipt time must be UTC and end in Z");
        }
        Ok(())
    }
}

fn make_receipt(
    signer: &signing::Signer,
    exit: i32,
    output: &str,
    argv: &[String],
    now: DateTime<Utc>,
    id: String,
) -> Result<String> {
    let fields = ReceiptFields {
        key_id: signer.key_id().to_string(),
        exit,
        output_sha256: sha256_hex(output.as_bytes()),
        argv_sha256: sha256_hex(&canonical_argv(argv)),
        time: now.to_rfc3339_opts(SecondsFormat::Secs, true),
        id,
    };
    fields.check_tokens()?;
    let sig = signer.sign_hex(&fields.signing_bytes());
    Ok(format!(
        "{TAG_V2} {ALGORITHM} {} {} {} {} {} {} {sig}",
        fields.key_id,
        fields.exit,
        fields.output_sha256,
        fields.argv_sha256,
        fields.time,
        fields.id
    ))
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Authentic {
        exit: i32,
        key_id: String,
        time: String,
        id: String,
    },
    Legacy,
    Invalid(String),
}

fn verify_receipt(public: &ed25519_dalek::VerifyingKey, body: &str, receipt: &str) -> Verdict {
    if receipt.starts_with(TAG_V1) {
        return Verdict::Legacy;
    }
    let invalid = |why: &str| Verdict::Invalid(why.to_string());
    let tokens: Vec<&str> = receipt.split(' ').collect();
    // YANA-EVIDENCE v2 ed25519 key_id exit output argv time id sig: ten tokens, single spaces.
    if tokens.len() != 10 || format!("{} {}", tokens[0], tokens[1]) != TAG_V2 {
        return invalid("malformed receipt");
    }
    if tokens[2] != ALGORITHM {
        return invalid("unsupported algorithm");
    }
    let Ok(exit) = tokens[4].parse::<i32>() else {
        return invalid("invalid exit code");
    };
    if exit.to_string() != tokens[4] {
        return invalid("invalid exit code");
    }
    let fields = ReceiptFields {
        key_id: tokens[3].to_string(),
        exit,
        output_sha256: tokens[5].to_string(),
        argv_sha256: tokens[6].to_string(),
        time: tokens[7].to_string(),
        id: tokens[8].to_string(),
    };
    if let Err(error) = fields.check_tokens().and_then(|()| fields.check_shapes()) {
        return Verdict::Invalid(format!("{error:#}"));
    }
    if fields.key_id != signing::key_id(public) {
        return invalid("receipt was signed by a different key than the one given");
    }
    if fields.output_sha256 != sha256_hex(body.as_bytes()) {
        return invalid("output altered: hash mismatch");
    }
    if signing::verify_hex(public, &fields.signing_bytes(), tokens[9]).is_err() {
        return invalid("signature invalid: not produced by the holder of this key");
    }
    Verdict::Authentic {
        exit,
        key_id: fields.key_id,
        time: fields.time,
        id: fields.id,
    }
}

#[cfg(test)]
mod tests;
