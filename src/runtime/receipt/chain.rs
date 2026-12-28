use super::log_file;
use crate::evidence::signing::{self, Signer};
use crate::filelock;
use crate::runtime::checkpoint::{self, Checkpoint, Head};
use anyhow::{bail, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::path::Path;
use std::time::Duration;

const MAX_ENTRY_BYTES: usize = 64 * 1024;
const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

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

fn checked_head<T: ChainedRecord>(
    file: &mut File,
    signer: &Signer,
) -> Result<(Option<Head>, Head)> {
    file.rewind()?;
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut previous = None;
    let mut head = Head {
        seq: None,
        hash: GENESIS.into(),
    };
    loop {
        line.clear();
        if reader
            .by_ref()
            .take(MAX_ENTRY_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok((previous, head));
        }
        if line.len() > MAX_ENTRY_BYTES || line.pop() != Some(b'\n') {
            bail!("receipt log contains an oversized or incomplete record");
        }
        let record: T = serde_json::from_slice(&line).context("invalid receipt log record")?;
        let fields = record.chain();
        let seq = next_seq(&head)?;
        if fields.seq != Some(seq)
            || fields.prev_hash != Some(&head.hash)
            || fields.key_id != Some(signer.key_id())
        {
            bail!("receipt chain does not link at sequence {seq}");
        }
        let sig = fields.sig.context("unsigned receipt record")?;
        signing::verify_hex(&signer.public_key(), &record.signing_bytes(), sig)
            .with_context(|| format!("invalid receipt signature at sequence {seq}"))?;
        previous = Some(head);
        head = Head {
            seq: Some(seq),
            hash: signing::sha256_hex(&line),
        };
    }
}

pub(super) fn append<T: ChainedRecord>(
    root: &Path,
    name: &str,
    state: &Path,
    signer: &Signer,
    mut record: T,
) -> Result<()> {
    let path = root.join(".yana-ai").join(name);
    let checkpoint = Checkpoint::for_log(state, &path)?;
    let mut file = log_file::open(root, name)?;
    if !filelock::lock_exclusive(&file, Duration::ZERO) {
        bail!("cannot lock receipt log {}", path.display());
    }
    log_file::check_visible(&file, &path)?;
    let (previous, head) = checked_head::<T>(&mut file, signer)?;
    let pinned = checkpoint.read()?;
    if let Some(pinned) = &pinned {
        checkpoint::check(pinned, previous.as_ref(), &head)?;
    }
    // Pin the empty or recovered head first. Otherwise two consecutive
    // checkpoint failures could put the log two records ahead of its pin.
    if pinned.as_ref() != Some(&head) {
        checkpoint.write(&head)?;
    }

    let seq = next_seq(&head)?;
    record.set_chain(seq, head.hash, signer.key_id().to_string());
    record.set_sig(signer.sign_hex(&record.signing_bytes()));
    let mut line = serde_json::to_vec(&record)?;
    let hash = signing::sha256_hex(&line);
    line.push(b'\n');
    if line.len() > MAX_ENTRY_BYTES {
        bail!("receipt exceeds {MAX_ENTRY_BYTES} byte limit");
    }
    file.write_all(&line)
        .context("cannot append signed receipt")?;
    file.sync_all().context("cannot sync signed receipt")?;
    checkpoint::sync_dir(&root.join(".yana-ai"))?;
    log_file::check_visible(&file, &path)?;
    checkpoint
        .write(&Head {
            seq: Some(seq),
            hash,
        })
        .context("receipt written but its checkpoint could not be saved")?;
    log_file::check_visible(&file, &path)
}
