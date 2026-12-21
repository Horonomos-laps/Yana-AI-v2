use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_POLL: Duration = Duration::from_millis(20);

pub(crate) struct RemovalRecord {
    file: PathBuf,
    original: Option<Vec<u8>>,
    accounts: BTreeSet<String>,
    _lock: File,
}

impl RemovalRecord {
    pub(crate) fn open(file: Option<PathBuf>) -> Result<Self> {
        let file = file.context("HOME is not set")?;
        let lock = lock(&file)?;
        let original = read_bytes(&file)?;
        let accounts = parse(&file, original.as_deref())?;
        Ok(Self {
            file,
            original,
            accounts,
            _lock: lock,
        })
    }

    /// Returns whether the record changed and needs to be restored on failure.
    pub(crate) fn note(&mut self, account: &str, removed: bool) -> Result<bool> {
        let changed = if removed {
            self.accounts.insert(account.to_string())
        } else {
            self.accounts.remove(account)
        };
        if changed {
            write(&self.file, &serde_json::to_vec(&self.accounts)?)?;
        }
        Ok(changed)
    }

    pub(crate) fn restore(&self) -> Result<()> {
        match &self.original {
            Some(bytes) => write(&self.file, bytes),
            None => fs::remove_file(&self.file).context("could not undo the new removal record"),
        }
    }
}

pub(crate) fn path(home: &Path) -> PathBuf {
    home.join(".yana").join("credentials-removed.json")
}

pub(crate) fn from_env() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| path(Path::new(&home)))
}

/// Status treats an unreadable or damaged record as empty.
pub(crate) fn read(file: &Path) -> BTreeSet<String> {
    read_bytes(file)
        .and_then(|bytes| parse(file, bytes.as_deref()))
        .unwrap_or_default()
}

fn read_bytes(file: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("could not read the credential removal record"),
    }
}

fn parse(file: &Path, bytes: Option<&[u8]>) -> Result<BTreeSet<String>> {
    let Some(bytes) = bytes else {
        return Ok(BTreeSet::new());
    };
    match serde_json::from_slice(bytes) {
        Ok(accounts) => Ok(accounts),
        Err(_) => bail!(
            "the credential removal record at {} is corrupt. Move it aside and retry, or repair it as a JSON array of account names",
            file.display()
        ),
    }
}

fn lock(file: &Path) -> Result<File> {
    // Lock a stable sidecar because publishing the record replaces its inode.
    let parent = file
        .parent()
        .context("the credential removal record has no directory")?;
    fs::create_dir_all(parent)
        .context("could not create the credential removal record directory")?;
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(file.with_extension("lock"))
        .context("could not open the credential removal record lock")?;
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) if start.elapsed() < LOCK_WAIT => {
                std::thread::sleep(LOCK_POLL);
            }
            Err(error) => {
                return Err(error).context("could not acquire the credential removal record lock")
            }
        }
    }
}

/// The record holds account names only. A rename publishes the synced replacement.
fn write(file: &Path, bytes: &[u8]) -> Result<()> {
    let staged = file.with_extension(format!("tmp.{}", std::process::id()));
    let mut temp = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged)
        .context("could not stage the credential removal record")?;
    let synced = temp.write_all(bytes).and_then(|()| temp.sync_all());
    drop(temp);
    let result = synced
        .context("could not write and sync the credential removal record")
        .and_then(|()| {
            fs::rename(&staged, file).context("could not replace the credential removal record")
        });
    if let Err(error) = result {
        if let Err(cleanup) = fs::remove_file(&staged) {
            return Err(error).context(format!(
                "could not clean up the staged credential removal record: {cleanup}"
            ));
        }
        return Err(error);
    }
    Ok(())
}
