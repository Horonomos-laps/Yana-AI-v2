use super::*;
use std::fs;
use std::sync::Arc;

#[test]
fn the_first_version_is_backed_up_once_and_the_mode_is_kept() {
    let f = fixture();
    let original = "{\"env\":{\"A\":\"1\"}}";
    write_settings(&f, original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(settings_path(&f.project), fs::Permissions::from_mode(0o600)).unwrap();
    }
    install(&f.project, &f.binary, false).unwrap();
    let backup = PathBuf::from(format!(
        "{}.yana-backup",
        settings_path(&f.project).display()
    ));
    assert_eq!(fs::read_to_string(&backup).unwrap(), original);
    uninstall(&f.project).unwrap();
    assert_eq!(
        fs::read_to_string(&backup).unwrap(),
        original,
        "the backup must not be replaced"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(settings_path(&f.project))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[cfg(unix)]
#[test]
fn a_symlinked_settings_file_stays_a_symlink() {
    let f = fixture();
    let real = f.project.join("shared-settings.json");
    fs::write(&real, "{}").unwrap();
    fs::create_dir_all(f.project.join(".claude")).unwrap();
    std::os::unix::fs::symlink(&real, settings_path(&f.project)).unwrap();
    install(&f.project, &f.binary, false).unwrap();
    assert!(fs::symlink_metadata(settings_path(&f.project))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        commands(&serde_json::from_str(&fs::read_to_string(&real).unwrap()).unwrap()).len(),
        4
    );
}

#[test]
fn gitignore_lines_are_added_once_and_existing_lines_kept() {
    let f = fixture();
    fs::write(f.project.join(".gitignore"), "target/").unwrap();
    install(&f.project, &f.binary, false).unwrap();
    install(&f.project, &f.binary, false).unwrap();
    let text = fs::read_to_string(f.project.join(".gitignore")).unwrap();
    assert!(text.starts_with("target/\n"));
    for line in IGNORE_LINES {
        assert_eq!(text.lines().filter(|l| *l == line).count(), 1, "{line}");
    }
}

#[test]
fn a_dry_run_writes_nothing() {
    let f = fixture();
    let planned = install(&f.project, &f.binary, true).unwrap();
    assert_eq!(commands(&planned).len(), 4);
    assert!(!settings_path(&f.project).exists());
    assert!(!f.project.join(".gitignore").exists());
}

#[cfg(unix)]
#[test]
fn installs_running_at_the_same_time_do_not_duplicate_or_lose_hooks() {
    let f = fixture();
    let project = Arc::new(f.project.clone());
    let binary = Arc::new(f.binary.clone());
    let workers: Vec<_> = (0..6)
        .map(|_| {
            let (p, b) = (Arc::clone(&project), Arc::clone(&binary));
            std::thread::spawn(move || install(&p, &b, false).unwrap())
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    assert_eq!(commands(&read_settings(&f)).len(), 4);
    let leftovers = fs::read_dir(f.project.join(".claude"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".yana-tmp"))
        .count();
    assert_eq!(leftovers, 0);
}
