use super::log_file;
use crate::evidence::signing::{self, Signer};
use crate::runtime::checkpoint::{self, Checkpoint, Head};
use anyhow::{ensure, Context, Result};
use ed25519_dalek::VerifyingKey;
use serde::{de::DeserializeOwned, Serialize};
use std::io::Write;
use std::path::Path;

pub(super) mod scan;
mod tail;

const MAX_ENTRY_BYTES: usize = 64 * 1024;
const MAX_LINE_BYTES: usize = 2 * MAX_ENTRY_BYTES + 1;
const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const INTERRUPTION_SEPARATOR: u8 = 0x1e;

#[cfg(test)]
thread_local! {
    pub(super) static SIGNATURE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) trait ChainedRecord: Serialize + DeserializeOwned {
    fn chain(&self) -> ChainFields<'_>;
    fn set_chain(&mut self, seq: u64, prev_hash: String, key_id: String);
    fn set_sig(&mut self, sig: String);
    fn signing_bytes(&self) -> Vec<u8>;
}

pub(super) struct ChainFields<'a> {
    pub seq: Option<u64>,
    pub prev_hash: Option<&'a str>,
    pub key_id: Option<&'a str>,
    pub sig: Option<&'a str>,
}

fn next_seq(head: &Head) -> Result<u64> {
    match head.seq {
        Some(seq) => seq.checked_add(1).context("receipt sequence overflow"),
        None => Ok(0),
    }
}

fn legacy_prefix_digest(line_hashes: &[String]) -> String {
    if line_hashes.is_empty() {
        return GENESIS.into();
    }
    let input = format!("YANA-LEGACY-PREFIX v2\n{}", line_hashes.join("\n"));
    signing::sha256_hex(input.as_bytes())
}

fn link_hash(head: &Head, torn: Option<&[u8]>) -> String {
    match torn {
        Some(bytes) => signing::sha256_hex(
            format!(
                "YANA-INTERRUPTED-RECEIPT v2\n{}\n{}",
                head.hash,
                signing::sha256_hex(bytes)
            )
            .as_bytes(),
        ),
        None => head.hash.clone(),
    }
}

fn normalized_line(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

fn is_blank(line: &[u8]) -> bool {
    std::str::from_utf8(line).is_ok_and(|text| text.trim().is_empty())
}

struct Entry<'a, T> {
    line: &'a [u8],
    torn: Option<&'a [u8]>,
    record: T,
}

impl<'a, T: ChainedRecord> Entry<'a, T> {
    fn parse(line: &'a [u8]) -> Result<Self> {
        let (torn, json) = match line
            .iter()
            .rposition(|&byte| byte == INTERRUPTION_SEPARATOR)
        {
            Some(0) => anyhow::bail!("receipt interruption has no evidence bytes"),
            Some(index) => (Some(&line[..index]), &line[index + 1..]),
            None => (None, line),
        };
        ensure!(json.len() < MAX_ENTRY_BYTES, "oversized receipt record");
        let record = serde_json::from_slice(json).context("invalid receipt log record")?;
        Ok(Self { line, torn, record })
    }

    fn is_legacy(&self) -> bool {
        let fields = self.record.chain();
        self.torn.is_none()
            && fields.sig.is_none()
            && fields.seq.is_none()
            && fields.prev_hash.is_none()
            && fields.key_id.is_none()
    }

    fn check_link(&self, previous: &Head) -> Result<()> {
        let seq = next_seq(previous)?;
        let fields = self.record.chain();
        ensure!(
            fields.sig.is_some(),
            "unsigned receipt record at sequence {seq}"
        );
        ensure!(
            fields.seq == Some(seq) && fields.prev_hash == Some(&link_hash(previous, self.torn)),
            "receipt chain does not link at sequence {seq}"
        );
        Ok(())
    }

    fn verify(&self, key: &VerifyingKey, key_id: &str) -> Result<Head> {
        let fields = self.record.chain();
        let seq = fields.seq.context("receipt has no sequence")?;
        let sig = fields.sig.context("unsigned receipt record")?;
        ensure!(
            fields.key_id == Some(key_id),
            "untrusted receipt key at sequence {seq}"
        );
        #[cfg(test)]
        SIGNATURE_CHECKS.with(|count| count.set(count.get() + 1));
        signing::verify_hex(key, &self.record.signing_bytes(), sig)
            .with_context(|| format!("invalid receipt signature at sequence {seq}"))?;
        Ok(Head {
            seq: Some(seq),
            hash: signing::sha256_hex(self.line),
        })
    }
}

pub(super) fn append<T: ChainedRecord>(
    root: &Path,
    name: &str,
    state: &Path,
    signer: &Signer,
    record: T,
) -> Result<()> {
    let path = root.join(".yana-ai").join(name);
    let checkpoint = Checkpoint::for_log(state, &path)?;
    let mut file = log_file::open(root, name)?;
    log_file::lock(&file, name)?;
    log_file::check_visible(&file, &path)?;
    let pinned = checkpoint.read()?;
    let tail = tail::read::<T>(&mut file, signer, pinned.is_some())?;
    if let Some(pinned) = &pinned {
        checkpoint::check(pinned, tail.previous.as_ref(), &tail.head)?;
    } else {
        ensure!(
            tail.torn.is_empty(),
            "interrupted receipt has no private checkpoint"
        );
    }
    let (line, head) = signed_line(record, signer, &tail)?;
    // Pin the empty or recovered head first. Otherwise two consecutive
    // checkpoint failures could put the log two records ahead of its pin.
    if pinned.as_ref() != Some(&tail.head) {
        checkpoint.write(&tail.head)?;
    }
    file.write_all(&line)
        .context("cannot append signed receipt")?;
    file.sync_all().context("cannot sync signed receipt")?;
    checkpoint::sync_dir(&root.join(".yana-ai"))?;
    log_file::check_visible(&file, &path)?;
    checkpoint
        .write(&head)
        .context("receipt written but its checkpoint could not be saved")?;
    log_file::check_visible(&file, &path)
}

fn signed_line<T: ChainedRecord>(
    mut record: T,
    signer: &Signer,
    tail: &scan::Tail,
) -> Result<(Vec<u8>, Head)> {
    let seq = next_seq(&tail.head)?;
    let torn = (!tail.torn.is_empty()).then_some(tail.torn.as_slice());
    record.set_chain(
        seq,
        link_hash(&tail.head, torn),
        signer.key_id().to_string(),
    );
    record.set_sig(signer.sign_hex(&record.signing_bytes()));
    let json = serde_json::to_vec(&record)?;
    ensure!(
        json.len() < MAX_ENTRY_BYTES,
        "receipt exceeds {MAX_ENTRY_BYTES} byte limit"
    );
    let mut line = Vec::new();
    if let Some(bytes) = torn {
        ensure!(
            bytes.len() + json.len() + 2 <= MAX_LINE_BYTES,
            "interrupted receipt exceeds {MAX_LINE_BYTES} byte limit"
        );
        line.extend_from_slice(bytes);
        line.push(INTERRUPTION_SEPARATOR);
    }
    line.extend_from_slice(&json);
    let hash = signing::sha256_hex(&line);
    let mut append = line.split_off(torn.map_or(0, <[u8]>::len));
    append.push(b'\n');
    Ok((
        append,
        Head {
            seq: Some(seq),
            hash,
        },
    ))
}
