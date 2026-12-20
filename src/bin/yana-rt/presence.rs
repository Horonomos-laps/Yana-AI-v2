#[cfg(any(test, target_os = "linux", target_os = "windows"))]
#[path = "presence/command.rs"]
mod command;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativePresence {
    Present,
    Absent,
    Unknown,
}

pub(crate) fn environment_present(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| !value.is_empty())
}

#[cfg(target_os = "macos")]
pub(crate) fn native_presence(account: &'static str) -> NativePresence {
    let (send, receive) = std::sync::mpsc::channel();
    let worker = std::thread::Builder::new().spawn(move || {
        let _ = send.send(keychain_presence(account));
    });
    if worker.is_err() {
        return NativePresence::Unknown;
    }
    receive
        .recv_timeout(std::time::Duration::from_secs(4))
        .unwrap_or(NativePresence::Unknown)
}

#[cfg(target_os = "macos")]
fn keychain_presence(account: &str) -> NativePresence {
    use security_framework::item::{ItemClass, ItemSearchOptions};

    const ITEM_NOT_FOUND: i32 = -25300;
    // The query uses the status code alone. The default return-data flag is off.
    match ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service("yana-ai")
        .account(account)
        .search()
    {
        Ok(_) => NativePresence::Present,
        Err(error) if error.code() == ITEM_NOT_FOUND => NativePresence::Absent,
        Err(_) => NativePresence::Unknown,
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn native_presence(account: &str) -> NativePresence {
    command::probe(command::linux_lookup(account), command::TIMEOUT)
}

#[cfg(target_os = "windows")]
pub(crate) fn native_presence(account: &str) -> NativePresence {
    command::probe(command::windows_lookup(account), command::TIMEOUT)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) fn native_presence(_account: &str) -> NativePresence {
    NativePresence::Absent
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;

    use super::environment_present;

    #[test]
    fn environment_presence_handles_non_utf8_empty_and_unset() {
        const NON_UTF8: &str = "YANA_TEST_STATUS_NON_UTF8";
        const EMPTY: &str = "YANA_TEST_STATUS_EMPTY";
        const UNSET: &str = "YANA_TEST_STATUS_UNSET";

        // Set up the environment in a child so other tests can run concurrently.
        if std::env::var_os(NON_UTF8).is_none() {
            let result = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "presence::tests::environment_presence_handles_non_utf8_empty_and_unset",
                ])
                .env_clear()
                .env(NON_UTF8, OsStr::from_bytes(b"\xff"))
                .env(EMPTY, "")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&result.stdout);
            assert!(result.status.success(), "{stdout}");
            assert!(stdout.contains("1 passed"), "{stdout}");
            return;
        }

        assert!(!environment_present(NON_UTF8));
        assert!(!environment_present(EMPTY));
        assert!(!environment_present(UNSET));
    }
}
