use anyhow::{bail, Result};
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

const POINTER_BYTES: usize = size_of::<*const libc::c_char>();

pub(crate) fn check_command(command: &Command) -> Result<()> {
    // The confined caller cleared the inherited environment before setting these entries.
    let argv = std::iter::once(command.get_program()).chain(command.get_args());
    let env = command.get_envs().filter_map(|(name, value)| {
        value.map(|value| name.as_bytes().len() + 1 + value.as_bytes().len())
    });
    check(argv.map(|arg| arg.as_bytes().len()), env)
}

pub(super) fn check(
    argv_lengths: impl Iterator<Item = usize>,
    env_lengths: impl Iterator<Item = usize>,
) -> Result<()> {
    // SAFETY: sysconf with this fixed query takes no pointers and has no side effects.
    let limit = unsafe { libc::sysconf(libc::_SC_ARG_MAX) };
    if limit <= 0 {
        bail!("cannot determine the macOS exec argument limit");
    }
    // Darwin charges for both terminating null pointers, each string's NUL and
    // each argv/envp pointer. The limit is shared by the profile, argv and environment.
    let bytes = argv_lengths
        .chain(env_lengths)
        .fold(2 * POINTER_BYTES, |total, len| {
            total.saturating_add(len).saturating_add(1 + POINTER_BYTES)
        });
    if bytes > limit as usize {
        bail!("sandbox profile, arguments and environment need {bytes} bytes, above the macOS exec limit of {limit}; move generated output or dependencies with protected aliases outside the confined folder, choose a smaller folder, or shorten the command or environment");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
