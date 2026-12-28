use super::scan::{self, Tail};
use super::{is_blank, normalized_line, ChainedRecord, Entry, MAX_LINE_BYTES};
use crate::evidence::signing::Signer;
use anyhow::{ensure, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

pub(super) fn read<T: ChainedRecord>(
    file: &mut File,
    signer: &Signer,
    pinned: bool,
) -> Result<Tail> {
    if pinned {
        if let Some(tail) = signed_tail::<T>(file, signer)? {
            return Ok(tail);
        }
    }
    // Bootstrap an unpinned log, bind a legacy prefix, or verify the complete
    // prefix before admitting a crash recovery.
    scan::read::<T>(file, signer)
}

fn signed_tail<T: ChainedRecord>(file: &mut File, signer: &Signer) -> Result<Option<Tail>> {
    let mut end = file.metadata()?.len();
    if end == 0 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(end - 1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    if last != [b'\n'] {
        return Ok(None);
    }
    end -= 1;
    let Some(current) = nonblank_line(file, &mut end)? else {
        return Ok(None);
    };
    let Some(previous) = nonblank_line(file, &mut end)? else {
        return Ok(None);
    };

    let previous = Entry::<T>::parse(normalized_line(&previous))?;
    let current = Entry::<T>::parse(normalized_line(&current))?;
    if previous.is_legacy() {
        return Ok(None);
    }
    let public = signer.public_key();
    let previous = previous.verify(&public, signer.key_id())?;
    current.check_link(&previous)?;
    let head = current.verify(&public, signer.key_id())?;
    Ok(Some(Tail {
        previous: Some(previous),
        head,
        torn: Vec::new(),
    }))
}

fn nonblank_line(file: &mut File, end: &mut u64) -> Result<Option<Vec<u8>>> {
    while *end > 0 {
        let line = read_backwards(file, end)?;
        if !is_blank(&line) {
            return Ok(Some(line));
        }
    }
    Ok(None)
}

fn read_backwards(file: &mut File, end: &mut u64) -> Result<Vec<u8>> {
    let mut chunk = [0; 8192];
    let mut line = Vec::new();
    while *end > 0 {
        let start = end.saturating_sub(chunk.len() as u64);
        let buf = &mut chunk[..(*end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(buf)?;
        let newline = buf.iter().rposition(|&byte| byte == b'\n');
        let first = newline.map_or(0, |index| index + 1);
        line.extend(buf[first..].iter().rev());
        ensure!(line.len() < MAX_LINE_BYTES, "oversized receipt log line");
        *end = start + newline.unwrap_or(0) as u64;
        if newline.is_some() {
            break;
        }
    }
    line.reverse();
    Ok(line)
}
