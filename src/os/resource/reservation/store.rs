use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use uuid::Uuid;

use super::Reservation;

pub(super) struct Store {
    directory: PathBuf,
}

impl Store {
    /// The caller supplies the project root. Reject symlinks in the store
    /// directories and non-regular files at both the data and lock paths.
    pub(super) fn open(root: &Path, create: bool) -> Result<Option<Self>> {
        let mut directory = root
            .canonicalize()
            .context("resolving reservation project root")?;
        for name in [".yana-ai", "os"] {
            directory.push(name);
            if create {
                match fs::create_dir(&directory) {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                    Err(error) => {
                        return Err(error)
                            .with_context(|| format!("creating {}", directory.display()))
                    }
                }
            }
            match fs::symlink_metadata(&directory) {
                Ok(metadata) if metadata.is_dir() && !is_link(&metadata) => {}
                Ok(_) => bail!(
                    "reservation store needs a real directory: {}",
                    directory.display()
                ),
                Err(error) if error.kind() == ErrorKind::NotFound && !create => return Ok(None),
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("inspecting {}", directory.display()))
                }
            }
        }
        Ok(Some(Self { directory }))
    }

    pub(super) fn load(&self) -> Result<Vec<Reservation>> {
        let path = self.data_path();
        if !regular_or_missing(&path)? {
            return Ok(Vec::new());
        }
        let file = match options().read(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error).with_context(|| format!("opening {}", path.display())),
        };
        check_open_file(&file, &path)?;
        serde_json::from_reader(std::io::BufReader::new(file))
            .with_context(|| format!("invalid reservation store {}", path.display()))
    }

    pub(super) fn persist(&self, reservations: &[Reservation]) -> Result<()> {
        let path = self.data_path();
        regular_or_missing(&path)?;
        let temporary = self
            .directory
            .join(format!(".resource-reservations.{}.tmp", Uuid::new_v4()));
        let mut file = options()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .with_context(|| format!("creating {}", temporary.display()))?;
        let result = (|| -> Result<()> {
            serde_json::to_writer_pretty(&mut file, reservations)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            drop(file);
            // Same-directory rename replaces the previous snapshot atomically.
            fs::rename(&temporary, &path)?;
            Ok(())
        })();
        if let Err(error) = result {
            if let Err(cleanup) = fs::remove_file(&temporary) {
                return Err(error).context(format!(
                    "could not remove {}: {cleanup}",
                    temporary.display()
                ));
            }
            return Err(error).with_context(|| format!("writing {}", path.display()));
        }
        Ok(())
    }

    /// The advisory lock covers the read, capacity check, and replacement.
    /// A busy caller can retry the whole operation from a fresh snapshot.
    #[cfg(any(unix, windows))]
    pub(super) fn lock(&self) -> Result<File> {
        let path = self.directory.join("resource-reservations.lock");
        regular_or_missing(&path)?;
        let mut options = options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options
            .read(true)
            .write(true)
            .create(true)
            .open(&path)
            .with_context(|| format!("opening reservation lock {}", path.display()))?;
        check_open_file(&file, &path)?;
        #[cfg(unix)]
        if !crate::filelock::lock_exclusive(&file, std::time::Duration::ZERO) {
            bail!("could not acquire reservation lock {}", path.display());
        }
        Ok(file)
    }

    #[cfg(not(any(unix, windows)))]
    pub(super) fn lock(&self) -> Result<File> {
        bail!("reservation store writes require a native file lock")
    }

    fn data_path(&self) -> PathBuf {
        self.directory.join("resource-reservations.json")
    }
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

fn check_open_file(file: &File, path: &Path) -> Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        bail!("reservation store needs a regular file: {}", path.display());
    }
    Ok(())
}

fn regular_or_missing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !is_link(&metadata) => Ok(true),
        Ok(_) => bail!("reservation store needs a regular file: {}", path.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("inspecting {}", path.display())),
    }
}
