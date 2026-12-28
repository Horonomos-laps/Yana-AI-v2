//! Bounded probes of fixed host executables for library callers.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::Instant;

// Keep the runtime and library on the same bounded process runner.
#[path = "../../../bin/yana-rt/program/runner.rs"]
pub(in crate::os) mod runner;

pub type Probe<'a> = &'a (dyn Fn(ProbeProgram, &[&str], Instant) -> Option<String> + Sync);

pub enum ProbeProgram {
    NvidiaSmi,
    #[cfg(target_os = "macos")]
    Sysctl,
    #[cfg(target_os = "macos")]
    SystemProfiler,
    #[cfg(target_os = "windows")]
    PowerShell,
}

impl ProbeProgram {
    fn paths(&self) -> &'static [&'static str] {
        match self {
            #[cfg(target_os = "linux")]
            Self::NvidiaSmi => &[
                "/usr/bin/nvidia-smi",
                "/usr/lib/wsl/lib/nvidia-smi",
                "/run/current-system/sw/bin/nvidia-smi",
            ],
            #[cfg(target_os = "macos")]
            Self::NvidiaSmi => &["/usr/local/bin/nvidia-smi"],
            #[cfg(target_os = "windows")]
            Self::NvidiaSmi => &[r"System32\nvidia-smi.exe"],
            #[cfg(target_os = "macos")]
            Self::Sysctl => &["/usr/sbin/sysctl"],
            #[cfg(target_os = "macos")]
            Self::SystemProfiler => &["/usr/sbin/system_profiler"],
            #[cfg(target_os = "windows")]
            Self::PowerShell => &[r"System32\WindowsPowerShell\v1.0\powershell.exe"],
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn system_root() -> Option<PathBuf> {
    Some(PathBuf::from("/"))
}

#[cfg(target_os = "windows")]
fn system_root() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemWindowsDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }

    // Ask Windows for the system directory instead of trusting SystemRoot
    // from the environment of an agent-controlled process.
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is writable for the supplied number of UTF-16 units.
    let len =
        unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return None;
    }
    let root = PathBuf::from(OsString::from_wide(&buffer[..len]));
    root.is_absolute().then_some(root)
}

pub(in crate::os) fn probe_stdout(
    program: ProbeProgram,
    args: &[&str],
    deadline: Instant,
) -> Option<String> {
    let root = system_root()?;
    program.paths().iter().find_map(|path| {
        let executable = root.join(path);
        fixed_stdout(&executable, &root, args, deadline)
    })
}

pub(in crate::os) fn fixed_stdout(
    path: &Path,
    cwd: &Path,
    args: &[&str],
    deadline: Instant,
) -> Option<String> {
    probe_with(
        args,
        deadline,
        || {
            let mut command = Command::new(path);
            command.current_dir(cwd).env_clear();
            #[cfg(target_os = "windows")]
            command.env("SystemRoot", cwd);
            Some(command)
        },
        runner::run,
    )
}

/// Run a probe using the runtime's executable resolver or the fixed system paths.
pub fn probe_with(
    args: &[&str],
    deadline: Instant,
    command: impl FnOnce() -> Option<Command>,
    run: impl FnOnce(Command, Instant, bool) -> Option<(ExitStatus, Vec<u8>)>,
) -> Option<String> {
    if Instant::now() >= deadline {
        return None;
    }
    let mut command = command()?;
    #[cfg(target_os = "windows")]
    {
        let system_dir = system_root()?.join("System32");
        let executable = Path::new(command.get_program());
        if !executable.starts_with(&system_dir)
            || !executable
                .canonicalize()
                .ok()?
                .starts_with(system_dir.canonicalize().ok()?)
        {
            return None;
        }
    }
    command.args(args);
    let (status, stdout) = run(command, deadline, true)?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_probe_never_resolves_a_program() {
        assert!(probe_with(
            &[],
            Instant::now(),
            || panic!("resolved after deadline"),
            runner::run
        )
        .is_none());
    }

    #[test]
    fn relative_probe_programs_are_refused() {
        let deadline = Instant::now() + std::time::Duration::from_secs(1);
        assert!(probe_with(&[], deadline, || Some(Command::new("true")), runner::run).is_none());
    }
}
