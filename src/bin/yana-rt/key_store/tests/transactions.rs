use std::cell::Cell;
use std::fs;

use super::*;

const ACCOUNT: &str = "OPENAI_API_KEY";
const PREVIOUS: &[u8] = b"fake-previous-value\xff";
const NEW: &[u8] = b"fake-replacement-value";
const OTHER_REMOVAL: &[u8] = b"[ \n  \"GROQ_API_KEY\" \n]\n";

fn staged_path(file: &Path) -> PathBuf {
    file.with_extension(format!("tmp.{}", std::process::id()))
}

fn assert_redacted(error: &anyhow::Error) {
    let output = format!("{error:?}");
    assert!(!output.contains("fake-previous-value"));
    assert!(!output.contains("fake-replacement-value"));
}

#[test]
fn record_errors_block_store_changes() {
    let dir = tempfile::tempdir().unwrap();
    let unreadable = dir.path().join("record");
    fs::create_dir(&unreadable).unwrap();
    let store = Fake::with_bytes(ACCOUNT, PREVIOUS);
    for (file, message) in [
        (None, "HOME is not set"),
        (
            Some(unreadable),
            "could not read the credential removal record",
        ),
    ] {
        let save_error = set("openai", false, false, &mut &b"key"[..], &store, || {
            file.clone()
        })
        .unwrap_err();
        let remove_error = remove("openai", false, &store, || file).unwrap_err();
        assert_eq!(save_error.to_string(), message);
        assert_eq!(remove_error.to_string(), message);
    }
    assert_eq!(store.reads.get(), 0);
    assert!(store.changes.borrow().is_empty());
    assert!(store.has_key(ACCOUNT, PREVIOUS));
}

#[test]
fn unsupported_storage_is_refused_before_opening_the_record_or_lock() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake {
        unavailable: true,
        ..Fake::with_bytes(ACCOUNT, PREVIOUS)
    };
    for error in [
        save("openai", NEW, &store, &file).unwrap_err(),
        save_key("openai", true, NEW, &store, &file).unwrap_err(),
        remove("openai", false, &store, || Some(file.clone())).unwrap_err(),
    ] {
        assert!(error.to_string().contains("only available on macOS"));
    }
    assert!(!file.parent().unwrap().exists());
    assert_eq!(store.reads.get(), 0);
    assert!(store.changes.borrow().is_empty());
}

#[test]
fn replacement_stops_when_reading_the_old_key_fails() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    fs::write(&file, OTHER_REMOVAL).unwrap();
    let store = Fake {
        fail_get: true,
        ..Fake::with_bytes(ACCOUNT, PREVIOUS)
    };
    let error = save("openai", NEW, &store, &file).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("could not read the existing key"));
    assert!(message.contains("Nothing was changed"));
    assert!(message.contains("`yana-rt os credential remove openai`"));
    assert!(message.contains("then `yana-rt os credential set openai`"));
    assert!(store.has_key(ACCOUNT, PREVIOUS));
    assert_eq!(store.reads.get(), 1);
    assert!(store.changes.borrow().is_empty());
    assert_eq!(fs::read(&file).unwrap(), OTHER_REMOVAL);
    fs::OpenOptions::new()
        .write(true)
        .open(file.with_extension("lock"))
        .unwrap()
        .try_lock()
        .unwrap();
    assert_redacted(&error);
}

#[test]
fn replacement_stops_when_deleting_the_old_key_fails() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    let store = Fake {
        fail_remove: true,
        ..Fake::with_bytes(ACCOUNT, PREVIOUS)
    };
    let error = save("openai", NEW, &store, &file).unwrap_err();
    assert_eq!(error.to_string(), "delete blocked");
    assert!(store.has_key(ACCOUNT, PREVIOUS));
    assert_eq!(*store.changes.borrow(), ["remove OPENAI_API_KEY"]);
    assert!(!file.exists());
    assert_redacted(&error);
}

#[test]
fn failed_replacement_restores_the_exact_old_key_and_reports_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    let prior = b"[\"OPENAI_API_KEY\"]";
    fs::write(&file, prior).unwrap();
    let store = Fake {
        fail_next_set: Cell::new(true),
        ..Fake::with_bytes(ACCOUNT, PREVIOUS)
    };
    let error = save("openai", NEW, &store, &file).unwrap_err();
    assert!(error.to_string().contains("The previous key was restored"));
    assert_eq!(error.root_cause().to_string(), "save blocked");
    assert!(store.has_key(ACCOUNT, PREVIOUS));
    assert_eq!(store.reads.get(), 1);
    assert_eq!(
        *store.changes.borrow(),
        [
            "remove OPENAI_API_KEY",
            "set OPENAI_API_KEY",
            "set OPENAI_API_KEY"
        ]
    );
    assert_eq!(fs::read(&file).unwrap(), prior);
    assert_redacted(&error);
}

#[test]
fn a_failed_first_save_leaves_the_record_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    let prior = b"[\"OPENAI_API_KEY\"]";
    fs::write(&file, prior).unwrap();
    let store = Fake {
        fail_add: true,
        fail_set: true,
        ..Fake::default()
    };
    for (result, cause) in [
        (save("openai", NEW, &store, &file), "save blocked"),
        (save_key("openai", true, NEW, &store, &file), "add blocked"),
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.root_cause().to_string(), cause);
        assert_redacted(&error);
        assert_eq!(fs::read(&file).unwrap(), prior);
    }
    assert_eq!(
        *store.changes.borrow(),
        ["remove OPENAI_API_KEY", "set OPENAI_API_KEY"]
    );
    assert!(store.items.borrow().is_empty());
}

#[test]
fn remove_stops_before_deleting_when_writing_the_record_fails() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    fs::write(&file, OTHER_REMOVAL).unwrap();
    fs::create_dir(staged_path(&file)).unwrap();
    let store = Fake::with_bytes(ACCOUNT, PREVIOUS);
    let error = remove("openai", false, &store, || Some(file.clone())).unwrap_err();
    assert_eq!(
        error.to_string(),
        "could not stage the credential removal record"
    );
    assert!(store.changes.borrow().is_empty());
    assert!(store.has_key(ACCOUNT, PREVIOUS));
    assert_eq!(fs::read(&file).unwrap(), OTHER_REMOVAL);
}

#[test]
fn set_reports_a_record_write_failure_after_saving_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    let prior = b"[\"OPENAI_API_KEY\"]";
    fs::write(&file, prior).unwrap();
    fs::create_dir(staged_path(&file)).unwrap();
    let store = Fake::with_bytes(ACCOUNT, PREVIOUS);
    let error = save("openai", NEW, &store, &file).unwrap_err();
    assert!(error.to_string().contains("the key was saved"));
    assert!(store.has_key(ACCOUNT, NEW));
    assert_eq!(fs::read(&file).unwrap(), prior);
    assert_redacted(&error);
}

#[test]
fn failed_delete_restores_an_existing_record_or_its_absence() {
    for prior in [
        None,
        Some(OTHER_REMOVAL),
        Some(&b"[ \"OPENAI_API_KEY\" ]\n"[..]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("removed.json");
        if let Some(prior) = prior {
            fs::write(&file, prior).unwrap();
        }
        let observed_file = file.clone();
        let store = Fake {
            fail_remove: true,
            before_remove: Some(Box::new(move || {
                assert!(removal_record::read(&observed_file).contains(ACCOUNT));
            })),
            ..Fake::with_bytes(ACCOUNT, PREVIOUS)
        };
        let error = remove("openai", false, &store, || Some(file.clone())).unwrap_err();
        assert_eq!(error.root_cause().to_string(), "delete blocked");
        if let Some(prior) = prior {
            assert_eq!(fs::read(&file).unwrap(), prior);
        } else {
            assert!(!file.exists());
        }
        assert!(store.has_key(ACCOUNT, PREVIOUS));
        assert_redacted(&error);
    }
}

#[test]
fn failed_delete_reports_a_record_rollback_failure() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    fs::write(&file, OTHER_REMOVAL).unwrap();
    let staged = staged_path(&file);
    let store = Fake {
        fail_remove: true,
        before_remove: Some(Box::new(move || fs::create_dir(&staged).unwrap())),
        ..Fake::with_bytes(ACCOUNT, PREVIOUS)
    };
    let error = remove("openai", false, &store, || Some(file.clone())).unwrap_err();
    assert!(error
        .to_string()
        .contains("could not restore the removal record"));
    assert_eq!(error.root_cause().to_string(), "delete blocked");
    let accounts = removal_record::read(&file);
    assert!(accounts.contains(ACCOUNT) && accounts.contains("GROQ_API_KEY"));
    assert!(store.has_key(ACCOUNT, PREVIOUS));
    assert_redacted(&error);
}

#[test]
fn set_and_remove_wait_for_the_same_record_lock_before_touching_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    fs::write(&file, OTHER_REMOVAL).unwrap();
    let lock = fs::File::create(file.with_extension("lock")).unwrap();
    lock.try_lock().unwrap();
    std::thread::scope(|scope| {
        let save = scope.spawn(|| {
            let store = Fake::with_bytes(ACCOUNT, PREVIOUS);
            let error = save("openai", NEW, &store, &file).unwrap_err();
            assert_eq!(store.reads.get(), 0);
            assert!(store.changes.borrow().is_empty());
            error
        });
        let remove = scope.spawn(|| {
            let store = Fake::with_bytes(ACCOUNT, PREVIOUS);
            let error = remove("openai", false, &store, || Some(file.clone())).unwrap_err();
            assert_eq!(store.reads.get(), 0);
            assert!(store.changes.borrow().is_empty());
            error
        });
        for error in [save.join().unwrap(), remove.join().unwrap()] {
            assert_eq!(
                error.to_string(),
                "could not acquire the credential removal record lock"
            );
        }
    });
    drop(lock);
    assert_eq!(fs::read(&file).unwrap(), OTHER_REMOVAL);
}
