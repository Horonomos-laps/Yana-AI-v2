use super::{
    is_blank, legacy_prefix_digest, normalized_line, ChainedRecord, Entry, MAX_LINE_BYTES,
};
use crate::evidence::signing::{self, Signer};
use crate::runtime::checkpoint::Head;
use anyhow::{bail, ensure, Context, Result};
use ed25519_dalek::VerifyingKey;
use serde::Serialize;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};

pub(in crate::runtime::receipt) struct Tail {
    pub previous: Option<Head>,
    pub head: Head,
    pub torn: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrokenRecord {
    pub line: usize,
    pub sequence: Option<u64>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Interruption {
    pub line: usize,
    pub sequence: Option<u64>,
    pub evidence_bytes: usize,
    pub recovered: bool,
}

pub(in crate::runtime::receipt) struct Scan {
    pub tail: Tail,
    pub verified: usize,
    pub legacy: usize,
    pub interruptions: Vec<Interruption>,
    pub broken: Option<BrokenRecord>,
}

impl Tail {
    fn set_legacy_head(&mut self, hashes: &[String]) {
        self.head = Head {
            seq: None,
            hash: legacy_prefix_digest(hashes),
        };
    }
}

pub(super) fn read<T: ChainedRecord>(file: &mut File, signer: &Signer) -> Result<Tail> {
    file.rewind()?;
    let public_key = signer.public_key();
    let scanned = inspect(
        file,
        |id| (id == signer.key_id()).then_some(public_key),
        |_: T| {},
    )?;
    if let Some(broken) = scanned.broken {
        bail!("{}", broken.detail);
    }
    Ok(scanned.tail)
}

pub(in crate::runtime::receipt) fn inspect<T: ChainedRecord>(
    reader: impl Read,
    key_for: impl Fn(&str) -> Option<VerifyingKey>,
    mut visit: impl FnMut(T),
) -> Result<Scan> {
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    let mut legacy = Vec::new();
    let mut scan = Scan {
        tail: Tail {
            previous: None,
            head: Head {
                seq: None,
                hash: legacy_prefix_digest(&[]),
            },
            torn: Vec::new(),
        },
        verified: 0,
        legacy: 0,
        interruptions: Vec::new(),
        broken: None,
    };
    for line_no in 1.. {
        bytes.clear();
        let count = reader
            .by_ref()
            .take(MAX_LINE_BYTES as u64 + 1)
            .read_until(b'\n', &mut bytes)?;
        if count == 0 {
            break;
        }
        if count > MAX_LINE_BYTES {
            scan.break_at(line_no, "oversized receipt log line".into());
            break;
        }
        if bytes.last() != Some(&b'\n') {
            scan.interruptions.push(Interruption {
                line: line_no,
                sequence: super::next_seq(&scan.tail.head).ok(),
                evidence_bytes: bytes.len(),
                recovered: false,
            });
            scan.tail.torn = bytes;
            break;
        }
        let line = normalized_line(&bytes[..count - 1]);
        if is_blank(line) {
            continue;
        }
        match scan.accept::<T>(line, line_no, &key_for, &mut legacy) {
            Ok(record) => visit(record),
            Err(error) => {
                scan.break_at(line_no, format!("{error:#}"));
                break;
            }
        }
    }
    if scan.tail.head.seq.is_none() {
        scan.tail.set_legacy_head(&legacy);
    }
    if scan.broken.is_some() {
        std::io::copy(&mut reader, &mut std::io::sink())?;
    }
    Ok(scan)
}

impl Scan {
    fn break_at(&mut self, line: usize, detail: String) {
        self.broken = Some(BrokenRecord {
            line,
            sequence: super::next_seq(&self.tail.head).ok(),
            detail,
        });
    }

    fn accept<T: ChainedRecord>(
        &mut self,
        line: &[u8],
        line_no: usize,
        key_for: &impl Fn(&str) -> Option<VerifyingKey>,
        legacy: &mut Vec<String>,
    ) -> Result<T> {
        let entry = Entry::<T>::parse(line)?;
        if entry.is_legacy() {
            ensure!(
                self.tail.head.seq.is_none(),
                "unsigned receipt after a signed record"
            );
            legacy.push(signing::sha256_hex(line));
            self.legacy += 1;
            return Ok(entry.record);
        }
        if self.tail.head.seq.is_none() {
            self.tail.set_legacy_head(legacy);
        }
        entry.check_link(&self.tail.head)?;
        let id = entry
            .record
            .chain()
            .key_id
            .context("receipt has no signing key id")?;
        let public_key = key_for(id).with_context(|| format!("untrusted receipt key {id}"))?;
        let head = entry.verify(&public_key, id)?;
        if let Some(evidence) = entry.torn {
            self.interruptions.push(Interruption {
                line: line_no,
                sequence: head.seq,
                evidence_bytes: evidence.len(),
                recovered: true,
            });
        }
        self.tail.previous = Some(std::mem::replace(&mut self.tail.head, head));
        self.verified += 1;
        Ok(entry.record)
    }
}
