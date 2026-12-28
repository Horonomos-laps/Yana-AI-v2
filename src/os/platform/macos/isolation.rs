//! macOS containment through the system sandbox launcher.

use std::path::{Component, Path};

use anyhow::{bail, Context, Result};

use super::super::contract::IsolationPlan;
#[cfg(target_os = "macos")]
use super::super::{capabilities::Support, contract::IsolationBackend, runner};

#[cfg(target_os = "macos")]
pub(crate) mod exec_size;

const SANDBOX_EXEC_PATH: &str = "/usr/bin/sandbox-exec";

#[cfg(target_os = "macos")]
pub struct Backend;

#[cfg(target_os = "macos")]
impl IsolationBackend for Backend {
    fn is_available(&self) -> Support {
        use std::process::Command;
        use std::time::{Duration, Instant};

        match std::fs::metadata(SANDBOX_EXEC_PATH) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Support::Unsupported,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Support::Unsupported;
            }
            Err(_) => return Support::Unknown,
        }
        let plan = IsolationPlan {
            deny_network: true,
            deny_system_reach: true,
            write_denied_paths: vec!["/private/var/empty".into()],
            ..IsolationPlan::default()
        };
        let Ok(args) = wrapped_argv(&plan, &["/usr/bin/true".into()]) else {
            return Support::Unknown;
        };
        let mut command = Command::new(&args[0]);
        command.current_dir("/").env_clear().args(&args[1..]);
        report_probe(
            runner::run(command, Instant::now() + Duration::from_secs(1), false)
                .map(|(status, _)| status.success()),
        )
    }

    fn wrap(&self, plan: &IsolationPlan, argv: &[String]) -> Result<Vec<String>> {
        wrapped_argv(plan, argv)
    }
}

#[cfg(target_os = "macos")]
fn report_probe(success: Option<bool>) -> Support {
    match success {
        Some(true) => Support::Supported,
        Some(false) => Support::Unsupported,
        None => Support::Unknown,
    }
}

fn wrapped_argv(plan: &IsolationPlan, argv: &[String]) -> Result<Vec<String>> {
    let executable = argv.first().context("cannot isolate an empty argv")?;
    validate_path(Path::new(executable)).context("invalid isolated executable")?;
    if argv.iter().any(|arg| arg.contains('\0')) {
        bail!("isolated command arguments cannot contain NUL");
    }

    let profile = build_profile(plan)?;
    let mut wrapped = vec![SANDBOX_EXEC_PATH.into(), "-p".into(), profile.rules];
    wrapped.extend(profile.parameters);
    wrapped.push("--".into());
    wrapped.extend_from_slice(argv);
    #[cfg(target_os = "macos")]
    exec_size::check(wrapped.iter().map(|arg| arg.len()), std::iter::empty())?;
    Ok(wrapped)
}

struct Profile {
    rules: String,
    parameters: Vec<String>,
}

impl Profile {
    /// Values go through sandbox-exec's argument vector. Only generated
    /// parameter names become part of the Scheme source.
    fn parameter(&mut self, value: &str) -> Result<String> {
        if value.contains('\0') {
            bail!("sandbox profile parameter cannot contain NUL");
        }
        let name = format!("YANA_{}", self.parameters.len() / 2);
        self.parameters.push("-D".into());
        self.parameters.push(format!("{name}={value}"));
        Ok(format!("(param \"{name}\")"))
    }

    fn path_parameter(&mut self, path: &Path) -> Result<String> {
        self.parameter(validate_path(path)?)
    }

    fn paths(&mut self, action: &str, filter: &str, paths: &[std::path::PathBuf]) -> Result<()> {
        for path in paths {
            let parameter = self.path_parameter(path)?;
            self.rules
                .push_str(&format!("({action} ({filter} {parameter}))"));
        }
        Ok(())
    }
}

fn validate_path(path: &Path) -> Result<&str> {
    let value = path.to_str().context("sandbox paths must be valid UTF-8")?;
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        bail!("sandbox paths must be absolute and contain no parent traversal");
    }
    Ok(value)
}

fn build_profile(plan: &IsolationPlan) -> Result<Profile> {
    let mut profile = Profile {
        rules: "(version 1)(allow default)".into(),
        parameters: Vec::new(),
    };
    if plan.deny_network {
        profile.rules.push_str("(deny network*)");
    }
    if !plan.write_allowed_paths.is_empty() {
        profile.rules.push_str("(deny file-write*)");
        profile.paths("allow file-write*", "subpath", &plan.write_allowed_paths)?;
    }
    // After the allows: the last matching rule wins.
    profile.paths("deny file-write*", "subpath", &plan.write_denied_paths)?;
    profile.paths("deny file-write*", "literal", &plan.write_denied_entries)?;
    for (folder, pattern) in &plan.write_denied_patterns {
        let folder = profile.path_parameter(folder)?;
        let pattern = profile.parameter(pattern)?;
        profile.rules.push_str(&format!(
            "(deny file-write* (require-all (subpath {folder}) (regex {pattern})))"
        ));
    }
    if plan.deny_hard_links {
        profile.rules.push_str("(deny file-link)");
    }
    profile.paths("deny file-read*", "subpath", &plan.read_denied_paths)?;
    if plan.deny_system_reach {
        for rule in SYSTEM_REACH_RULES {
            profile.rules.push_str(rule);
        }
    }
    Ok(profile)
}

const SYSTEM_REACH_RULES: &[&str] = &[
    "(deny appleevent-send)",
    "(deny lsopen)",
    "(deny user-preference-write)",
    "(deny mach-lookup mach-register mach-cross-domain-lookup mach-per-user-lookup)",
    "(deny ipc-posix*)",
    "(deny darwin-notification-post distributed-notification-post)",
    // Denying sysctl-write breaks compiler and runtime startup. macOS already
    // prevents ordinary accounts from changing privileged kernel settings.
    "(deny nvram-set nvram-delete iokit-set-properties)",
    "(deny signal)",
    "(allow signal (target same-sandbox))",
    "(deny process-info*)",
    "(allow process-info* (target same-sandbox))",
    "(deny mach-priv-task-port)",
    "(allow mach-priv-task-port (target same-sandbox))",
    "(deny file-read* file-write* file-ioctl (regex #\"^/dev/(tty|pty)\"))",
];

#[cfg(test)]
mod tests;
