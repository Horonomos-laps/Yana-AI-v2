use super::*;

#[test]
fn state_dir_override_must_be_absolute_and_outside_a_checkout() {
    assert!(check_override(Path::new("relative/state")).is_err());
    assert!(check_override(Path::new("/tmp/../etc/yana")).is_err());
    let cwd = std::env::current_dir().unwrap();
    assert!(
        check_override(&cwd.join("state")).is_err(),
        "under the current directory"
    );
    let checkout = tempfile::tempdir().unwrap();
    fs::create_dir(checkout.path().join(".git")).unwrap();
    assert!(
        check_override(&checkout.path().join("keys")).is_err(),
        "inside a git checkout"
    );
    let plain = tempfile::tempdir().unwrap();
    assert!(check_override(&plain.path().join("keys")).is_ok());
}

#[cfg(unix)]
#[test]
fn a_symlinked_ancestor_cannot_place_the_state_dir_inside_a_checkout() {
    let checkout = tempfile::tempdir().unwrap();
    fs::create_dir(checkout.path().join(".git")).unwrap();
    fs::create_dir(checkout.path().join("sub")).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let link = outside.path().join("link");
    std::os::unix::fs::symlink(checkout.path().join("sub"), &link).unwrap();
    assert!(
        check_override(&link.join("state")).is_err(),
        "link into a git checkout"
    );
    assert!(check_override(&link).is_err(), "the link itself");

    let cwd = std::env::current_dir().unwrap();
    let into_cwd = outside.path().join("cwdlink");
    std::os::unix::fs::symlink(&cwd, &into_cwd).unwrap();
    assert!(
        check_override(&into_cwd.join("state")).is_err(),
        "link into the current directory"
    );

    let plain = tempfile::tempdir().unwrap();
    let ok_link = outside.path().join("oklink");
    std::os::unix::fs::symlink(plain.path(), &ok_link).unwrap();
    let resolved = check_override(&ok_link.join("keys")).unwrap();
    assert_eq!(
        resolved,
        fs::canonicalize(plain.path()).unwrap().join("keys"),
        "the resolved path is returned"
    );
}

#[cfg(unix)]
#[test]
fn state_dir_must_not_be_writable_by_group_or_others() {
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("state");
    ensure_dir(&dir).unwrap();
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for bad in [0o770, 0o707, 0o777] {
        fs::set_permissions(&dir, fs::Permissions::from_mode(bad)).unwrap();
        assert!(ensure_dir(&dir).is_err(), "accepted mode {bad:o}");
    }
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();
    assert!(ensure_dir(&dir).is_ok(), "group read/execute is fine");
}

/// Threads of one process share a process id, so a temp file named after the pid alone is
/// shared too: one thread renamed it away and the other's rename failed with ENOENT.
#[test]
fn concurrent_first_use_in_one_process_installs_the_keys_without_error() {
    for round in 0..40 {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join(format!("state-{round}"));
        ensure_dir(&dir).unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (dir, barrier) = (dir.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    load_or_create_in(&dir).map(|s| to_hex(s.public_key().as_bytes()))
                })
            })
            .collect();
        let keys: Vec<String> = handles
            .into_iter()
            .map(|h| h.join().unwrap().expect("first use must not fail"))
            .collect();
        assert!(
            keys.windows(2).all(|w| w[0] == w[1]),
            "every thread must end up with the same key"
        );
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn key_is_created_once_with_private_mode_and_reused() {
    let dir = tempfile::tempdir().unwrap();
    let secret_path = dir.path().join(SECRET_FILE);
    let first = create_secret(dir.path(), &secret_path).unwrap();
    let mode = fs::metadata(&secret_path).unwrap().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let second = read_secret(&secret_path).unwrap().unwrap();
    assert_eq!(first.key_id(), second.key_id());
    // A racing creator ends up with the existing key, not a new one.
    let raced = create_secret(dir.path(), &secret_path).unwrap();
    assert_eq!(raced.key_id(), first.key_id());
    // No temporary files are left behind.
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[cfg(unix)]
#[test]
fn a_key_readable_by_others_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let secret_path = dir.path().join(SECRET_FILE);
    create_secret(dir.path(), &secret_path).unwrap();
    fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o644)).unwrap();
    let error = read_secret(&secret_path).unwrap_err().to_string();
    assert!(error.contains("accessible to other users"), "{error}");
}

#[test]
fn the_secret_never_appears_in_debug_or_errors() {
    let dir = tempfile::tempdir().unwrap();
    let secret_path = dir.path().join(SECRET_FILE);
    let signer = create_secret(dir.path(), &secret_path).unwrap();
    let secret_hex = fs::read_to_string(&secret_path).unwrap().trim().to_string();
    assert!(!format!("{signer:?}").contains(&secret_hex));
    fs::write(&secret_path, format!("{}zz\n", &secret_hex[..62])).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let error = format!("{:#}", read_secret(&secret_path).unwrap_err());
    assert!(!error.contains(&secret_hex[..62]), "{error}");
}
