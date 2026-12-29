#[path = "program/path.rs"]
mod path;
#[path = "program/runner.rs"]
mod runner;

use std::{env, path::PathBuf, process::Command};

use path::{repository_bounds, resolve_program_in, safe_path_dirs};
pub(crate) use runner::run;

pub(crate) enum Program {
    NvidiaSmi,
    #[cfg(target_os = "linux")]
    SecretTool,
    #[cfg(target_os = "macos")]
    Sysctl,
    #[cfg(target_os = "macos")]
    SystemProfiler,
    #[cfg(target_os = "windows")]
    Cmdkey,
    #[cfg(target_os = "windows")]
    PowerShell,
}

impl Program {
    pub(crate) fn command(self) -> Option<Command> {
        let child_dir = child_directory()?;
        let fixed_paths = self.fixed_paths().iter().map(|path| child_dir.join(path));
        #[cfg(target_os = "linux")]
        let fallback_name = Some(self.fallback_name());
        #[cfg(not(target_os = "linux"))]
        let fallback_name = None;

        let home = env::var_os("HOME").and_then(|home| PathBuf::from(home).canonicalize().ok());
        let repository = env::current_dir()
            .ok()
            .and_then(|cwd| repository_bounds(&cwd, home.as_deref()));
        let repository = repository.as_deref();
        let path = env::var_os("PATH");
        let dirs = safe_path_dirs(path.as_deref(), repository);
        let executable = resolve_program_in(fixed_paths, fallback_name, &dirs, repository)?;
        let mut command = Command::new(executable);
        command.current_dir(child_dir);
        match env::join_paths(dirs).ok().filter(|path| !path.is_empty()) {
            Some(path) => command.env("PATH", path),
            None => command.env_remove("PATH"),
        };
        Some(command)
    }

    fn fixed_paths(&self) -> &'static [&'static str] {
        match self {
            #[cfg(target_os = "linux")]
            Self::NvidiaSmi => &[
                "/usr/bin/nvidia-smi",
                "/usr/lib/wsl/lib/nvidia-smi",
                "/run/current-system/sw/bin/nvidia-smi",
            ],
            #[cfg(target_os = "linux")]
            Self::SecretTool => &[
                "/usr/bin/secret-tool",
                "/bin/secret-tool",
                "/run/current-system/sw/bin/secret-tool",
            ],
            #[cfg(target_os = "macos")]
            Self::NvidiaSmi => &["/usr/local/bin/nvidia-smi"],
            #[cfg(target_os = "macos")]
            Self::Sysctl => &["/usr/sbin/sysctl"],
            #[cfg(target_os = "macos")]
            Self::SystemProfiler => &["/usr/sbin/system_profiler"],
            #[cfg(target_os = "windows")]
            Self::NvidiaSmi => &[r"System32\nvidia-smi.exe"],
            #[cfg(target_os = "windows")]
            Self::Cmdkey => &[r"System32\cmdkey.exe"],
            #[cfg(target_os = "windows")]
            Self::PowerShell => &[r"System32\WindowsPowerShell\v1.0\powershell.exe"],
        }
    }

    #[cfg(target_os = "linux")]
    fn fallback_name(&self) -> &'static str {
        match self {
            Self::NvidiaSmi => "nvidia-smi",
            Self::SecretTool => "secret-tool",
        }
    }
}

fn child_directory() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let directory = PathBuf::from(env::var_os("SystemRoot")?);
    #[cfg(not(target_os = "windows"))]
    let directory = PathBuf::from("/");
    directory.is_absolute().then_some(directory)
}

#[cfg(test)]
mod tests {
    use super::Program;

    #[cfg(target_os = "macos")]
    #[test]
    fn programs_come_from_fixed_macos_paths() {
        assert_eq!(Program::Sysctl.fixed_paths(), ["/usr/sbin/sysctl"]);
        assert_eq!(
            Program::SystemProfiler.fixed_paths(),
            ["/usr/sbin/system_profiler"]
        );
        assert_eq!(
            Program::NvidiaSmi.fixed_paths(),
            ["/usr/local/bin/nvidia-smi"]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn programs_come_from_fixed_linux_paths_first() {
        assert_eq!(
            Program::SecretTool.fixed_paths(),
            [
                "/usr/bin/secret-tool",
                "/bin/secret-tool",
                "/run/current-system/sw/bin/secret-tool"
            ]
        );
        assert_eq!(Program::SecretTool.fallback_name(), "secret-tool");
        assert_eq!(
            Program::NvidiaSmi.fixed_paths(),
            [
                "/usr/bin/nvidia-smi",
                "/usr/lib/wsl/lib/nvidia-smi",
                "/run/current-system/sw/bin/nvidia-smi"
            ]
        );
        assert_eq!(Program::NvidiaSmi.fallback_name(), "nvidia-smi");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn programs_come_from_the_windows_system_folder() {
        assert_eq!(Program::Cmdkey.fixed_paths(), [r"System32\cmdkey.exe"]);
        assert_eq!(
            Program::PowerShell.fixed_paths(),
            [r"System32\WindowsPowerShell\v1.0\powershell.exe"]
        );
        assert_eq!(
            Program::NvidiaSmi.fixed_paths(),
            [r"System32\nvidia-smi.exe"]
        );
    }
}
