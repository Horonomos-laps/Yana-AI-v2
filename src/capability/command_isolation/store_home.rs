#[cfg(unix)]
use anyhow::Context;
use anyhow::{bail, Result};
use std::path::PathBuf;

/// A child can override HOME. The policy follows the effective account.
pub(super) fn account_home() -> Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::ffi::{CStr, OsStr};
        use std::os::unix::ffi::OsStrExt;
        let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut result = std::ptr::null_mut();
        let mut buffer = vec![0; 64 * 1024];
        // SAFETY: this storage lives until the result's C string has been copied.
        let status = unsafe {
            libc::getpwuid_r(
                libc::geteuid(),
                entry.as_mut_ptr(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut result,
            )
        };
        if status != 0 {
            return Err(std::io::Error::from_raw_os_error(status))
                .context("look up the account home");
        }
        if result.is_null() {
            bail!("the effective account has no home directory");
        }
        // SAFETY: a non-null result means getpwuid_r initialized the entry and its strings.
        let directory = unsafe { CStr::from_ptr(entry.assume_init().pw_dir) };
        let path = PathBuf::from(OsStr::from_bytes(directory.to_bytes()));
        if !path.is_absolute() {
            bail!("the effective account home is not absolute");
        }
        Ok(path)
    }
    #[cfg(not(unix))]
    bail!("command isolation policy is unavailable on this platform")
}
