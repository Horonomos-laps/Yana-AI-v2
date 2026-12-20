use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use super::*;

#[derive(Default)]
struct Fake {
    items: RefCell<HashMap<String, String>>,
    changes: RefCell<Vec<String>>,
    fail_set: bool,
}

impl Fake {
    fn with(account: &str, value: &str) -> Self {
        let fake = Self::default();
        fake.items.borrow_mut().insert(account.into(), value.into());
        fake
    }
}

impl KeyStore for Fake {
    fn set(&self, account: &str, value: &str) -> Result<()> {
        self.changes.borrow_mut().push(format!("set {account}"));
        if self.fail_set {
            bail!("locked");
        }
        self.items.borrow_mut().insert(account.into(), value.into());
        Ok(())
    }

    fn add(&self, account: &str, value: &str) -> Result<bool> {
        let mut items = self.items.borrow_mut();
        if items.contains_key(account) {
            return Ok(false);
        }
        self.changes.borrow_mut().push(format!("add {account}"));
        items.insert(account.into(), value.into());
        Ok(true)
    }

    fn remove(&self, account: &str) -> Result<()> {
        self.changes.borrow_mut().push(format!("remove {account}"));
        self.items.borrow_mut().remove(account);
        Ok(())
    }
}

fn save(provider: &str, mut input: &[u8], store: &Fake, file: &Path) -> Result<u8> {
    set(provider, false, false, &mut input, store, || {
        Some(file.to_path_buf())
    })
}

#[test]
fn saving_trims_the_final_newline_and_removing_is_repeatable() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake::default();
    assert_eq!(save("groq", b"  gsk-test\r\n", &store, &file).unwrap(), 0);
    assert_eq!(store.items.borrow()["GROQ_API_KEY"], "gsk-test");
    for _ in 0..2 {
        remove("groq", false, &store, || Some(file.clone())).unwrap();
    }
    assert!(store.items.borrow().is_empty());
    assert!(removal_record::read(&file).contains("GROQ_API_KEY"));
}

#[test]
fn provider_lookup_normalizes_ids_and_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake::default();
    save("  ClAuDe\t", b"key", &store, &file).unwrap();
    assert!(store.items.borrow().contains_key("ANTHROPIC_API_KEY"));
    remove("  AnThRoPiC\t", false, &store, || Some(file.clone())).unwrap();
    assert!(store.items.borrow().is_empty());
    assert!(removal_record::read(&file).contains("ANTHROPIC_API_KEY"));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "touches the real Keychain"]
fn real_keychain_round_trip() {
    let account = format!("YANA_SELFTEST_ACCOUNT_{}", uuid::Uuid::new_v4());
    let store = NativeKeyStore;
    assert!(store.add(&account, "made-up-value").unwrap());
    let duplicate = store.add(&account, "another-made-up-value");
    store.remove(&account).unwrap();
    assert!(!duplicate.unwrap());
}

#[test]
fn bad_keys_are_refused_without_being_stored() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake::default();
    let long = vec![b'a'; MAX_KEY_BYTES + 1];
    for bad in [
        &b""[..],
        b"\n",
        b"two words",
        b"line\nbreak",
        b"nul\0byte",
        b"\xff\xfe",
        "\u{feff}sk".as_bytes(),
        "sk\u{200b}x".as_bytes(),
        "khóa".as_bytes(),
        &long,
    ] {
        assert!(save("openai", bad, &store, &file).is_err());
    }
    assert!(store.changes.borrow().is_empty());
    assert!(save("openai", &vec![b'a'; MAX_KEY_BYTES], &store, &file).is_ok());
}

#[test]
fn errors_do_not_repeat_keys() {
    let store = Fake::default();
    let errors = [
        set(
            "openai",
            false,
            false,
            &mut &b"sk-secret value"[..],
            &store,
            || unreachable!(),
        )
        .unwrap_err(),
        remove("sk-secret", false, &store, || unreachable!()).unwrap_err(),
        refuse_extra(&["sk-secret".to_string()]).unwrap_err(),
    ];
    for error in errors {
        assert!(!format!("{error:?}").contains("sk-secret"));
    }
}

#[test]
fn an_agent_command_cannot_change_keys_or_read_input() {
    let store = Fake::with("OPENAI_API_KEY", "stored");
    let mut input = &b"theirs"[..];
    for if_absent in [false, true] {
        assert!(set(
            "openai",
            if_absent,
            true,
            &mut input,
            &store,
            || unreachable!()
        )
        .is_err());
    }
    assert!(remove("openai", true, &store, || unreachable!()).is_err());
    assert_eq!(input, b"theirs");
    assert!(store.changes.borrow().is_empty());
}

#[test]
fn ineligible_providers_cannot_be_saved_or_removed() {
    let store = Fake::default();
    for name in [
        "custom",
        "ollama",
        "vllm",
        "nonexistent",
        "",
        "OPENAI_API_KEY",
        "../openai",
        "openai\0",
        "9router",
        "nine-router",
        &"a".repeat(65_536),
    ] {
        let mut input = &b"key"[..];
        for if_absent in [false, true] {
            assert!(set(
                name,
                if_absent,
                false,
                &mut input,
                &store,
                || unreachable!()
            )
            .is_err());
        }
        assert!(remove(name, false, &store, || unreachable!()).is_err());
        assert_eq!(input, b"key");
    }
    assert!(store.changes.borrow().is_empty());
}

#[test]
fn saving_replaces_the_old_item_instead_of_updating_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake::with("OPENAI_API_KEY", "old");
    save("openai", b"new", &store, &file).unwrap();
    assert_eq!(
        *store.changes.borrow(),
        ["remove OPENAI_API_KEY", "set OPENAI_API_KEY"]
    );
    store.changes.borrow_mut().clear();
    assert!(save("openai", b"two words", &store, &file).is_err());
    assert!(store.changes.borrow().is_empty());
}

#[test]
fn a_failed_replacement_leaves_the_old_item_removed() {
    let store = Fake {
        fail_set: true,
        ..Fake::with("OPENAI_API_KEY", "old")
    };
    let error = set(
        "openai",
        false,
        false,
        &mut &b"new"[..],
        &store,
        || unreachable!(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the earlier key was removed, so enter the key again"
    );
    assert!(store.items.borrow().is_empty());
}

#[test]
fn saving_only_if_absent_exits_three_and_leaves_key_and_record_alone() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake::with("OPENAI_API_KEY", "newer");
    removal_record::note(Some(&file), "OPENAI_API_KEY", true).unwrap();
    removal_record::note(Some(&file), "GROQ_API_KEY", true).unwrap();
    let save_if_absent = |provider, mut input: &[u8]| {
        set(provider, true, false, &mut input, &store, || {
            Some(file.clone())
        })
    };
    assert_eq!(save_if_absent("openai", b"older").unwrap(), 3);
    assert_eq!(store.items.borrow()["OPENAI_API_KEY"], "newer");
    assert!(store.changes.borrow().is_empty());
    assert!(removal_record::read(&file).contains("OPENAI_API_KEY"));
    assert_eq!(save_if_absent("groq", b"first\n").unwrap(), 0);
    assert_eq!(store.items.borrow()["GROQ_API_KEY"], "first");
    assert!(!removal_record::read(&file).contains("GROQ_API_KEY"));
}

#[test]
fn saving_only_if_absent_validates_the_input_even_if_an_item_exists() {
    let store = Fake::with("OPENAI_API_KEY", "old");
    let mut invalid = &b"two words"[..];
    let record = || unreachable!();
    assert!(set("openai", true, false, &mut invalid, &store, record).is_err());
    assert!(store.changes.borrow().is_empty());
}

#[test]
fn a_removal_is_remembered_until_a_key_is_saved_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake::default();
    assert!(removal_record::read(&file).is_empty());
    for provider in ["openai", "openai", "groq"] {
        remove(provider, false, &store, || Some(file.clone())).unwrap();
    }
    assert_eq!(
        removal_record::read(&file).into_iter().collect::<Vec<_>>(),
        ["GROQ_API_KEY", "OPENAI_API_KEY"]
    );
    save("openai", b"key", &store, &file).unwrap();
    assert_eq!(
        removal_record::read(&file).into_iter().collect::<Vec<_>>(),
        ["GROQ_API_KEY"]
    );
}

#[test]
fn a_damaged_removal_record_reads_as_empty_and_is_rewritten() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    for bad in [&b""[..], b"{", b"{\"a\":1}", b"\xff\xfe"] {
        std::fs::write(&file, bad).unwrap();
        assert!(removal_record::read(&file).is_empty());
    }
    remove("openai", false, &Fake::default(), || Some(file.clone())).unwrap();
    assert_eq!(removal_record::read(&file).len(), 1);
}

#[test]
fn record_errors_follow_the_store_change() {
    let store = Fake::default();
    let save_error = set("openai", false, false, &mut &b"key"[..], &store, || None).unwrap_err();
    assert_eq!(
        save_error.to_string(),
        "the key was saved, but the removal record was not updated"
    );
    assert_eq!(save_error.root_cause().to_string(), "HOME is not set");
    assert!(store.items.borrow().contains_key("OPENAI_API_KEY"));
    let remove_error = remove("openai", false, &store, || None).unwrap_err();
    assert_eq!(
        remove_error.to_string(),
        "the key was removed, but the removal was not recorded"
    );
    assert_eq!(remove_error.root_cause().to_string(), "HOME is not set");
    assert!(store.items.borrow().is_empty());
}
