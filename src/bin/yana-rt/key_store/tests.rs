use std::path::Path;

use super::test_store::Fake;
use super::*;

#[path = "tests/transactions.rs"]
mod transactions;

fn save(provider: &str, input: &[u8], store: &Fake, file: &Path) -> Result<u8> {
    save_key(provider, false, input, store, file)
}

fn save_key(
    provider: &str,
    if_absent: bool,
    mut input: &[u8],
    store: &Fake,
    file: &Path,
) -> Result<u8> {
    set(provider, if_absent, false, &mut input, store, || {
        Some(file.to_path_buf())
    })
}

#[test]
fn saving_trims_the_final_newline_and_removing_is_repeatable() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake::default();
    assert_eq!(save("groq", b"  gsk-test\r\n", &store, &file).unwrap(), 0);
    assert!(store.has_key("GROQ_API_KEY", b"gsk-test"));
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
    let added = store.get(&account);
    let duplicate = store.add(&account, "another-made-up-value");
    let replaced = store.set(&account, b"replacement-value");
    let updated = store.get(&account);
    store.remove(&account).unwrap();
    assert!(added.unwrap().as_deref() == Some(&b"made-up-value"[..]));
    assert!(!duplicate.unwrap());
    replaced.unwrap();
    assert!(updated.unwrap().as_deref() == Some(&b"replacement-value"[..]));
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
    assert_eq!(store.reads.get(), 1);
    store.changes.borrow_mut().clear();
    assert!(save("openai", b"two words", &store, &file).is_err());
    assert!(store.changes.borrow().is_empty());
}

#[test]
fn a_failed_replacement_reports_when_the_old_item_cannot_be_restored() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake {
        fail_set: true,
        ..Fake::with("OPENAI_API_KEY", "old")
    };
    let error = save("openai", b"new", &store, &file).unwrap_err();
    assert!(error
        .to_string()
        .contains("The key is gone and must be entered again"));
    assert_eq!(error.root_cause().to_string(), "save blocked");
    assert_eq!(store.reads.get(), 1);
    assert_eq!(store.changes.borrow().len(), 3);
    assert!(store.items.borrow().is_empty());
    assert!(!file.exists());
}

#[test]
fn saving_only_if_absent_exits_three_and_leaves_key_and_record_alone() {
    let dir = tempfile::tempdir().unwrap();
    let file = removal_record::path(dir.path());
    let store = Fake {
        fail_get: true,
        ..Fake::with("OPENAI_API_KEY", "newer")
    };
    let mut record = RemovalRecord::open(Some(file.clone())).unwrap();
    record.note("OPENAI_API_KEY", true).unwrap();
    record.note("GROQ_API_KEY", true).unwrap();
    drop(record);
    let save_if_absent = |provider, input: &[u8]| save_key(provider, true, input, &store, &file);
    assert_eq!(save_if_absent("openai", b"older").unwrap(), 3);
    assert!(store.has_key("OPENAI_API_KEY", b"newer"));
    assert!(store.changes.borrow().is_empty());
    assert!(removal_record::read(&file).contains("OPENAI_API_KEY"));
    assert_eq!(save_if_absent("groq", b"first\n").unwrap(), 0);
    assert!(store.has_key("GROQ_API_KEY", b"first"));
    assert!(!removal_record::read(&file).contains("GROQ_API_KEY"));
    assert_eq!(store.reads.get(), 0);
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
fn a_damaged_removal_record_reads_as_empty_for_status_and_blocks_mutations() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("removed.json");
    let store = Fake::with("OPENAI_API_KEY", "stored");
    for bad in [
        &b""[..],
        b"{",
        b"{\"a\":1}",
        b"[false]",
        b"\"fake-corrupt-secret\"",
        b"\xff\xfe",
    ] {
        std::fs::write(&file, bad).unwrap();
        assert!(removal_record::read(&file).is_empty());
        let errors = [
            save("openai", b"key", &store, &file).unwrap_err(),
            save_key("openai", true, b"key", &store, &file).unwrap_err(),
            remove("openai", false, &store, || Some(file.clone())).unwrap_err(),
        ];
        for error in errors {
            let message = error.to_string();
            assert!(message.contains(&file.display().to_string()));
            assert!(message.contains("Move it aside and retry"));
            assert!(!format!("{error:#}").contains("fake-corrupt-secret"));
        }
        assert!(std::fs::read(&file).unwrap() == bad);
    }
    assert_eq!(store.reads.get(), 0);
    assert!(store.changes.borrow().is_empty());
    assert!(store.has_key("OPENAI_API_KEY", b"stored"));
}

#[test]
fn a_stored_key_is_found_for_its_provider_only() {
    let store = Fake::with("OPENAI_API_KEY", " key-1\n");
    let found = |provider| stored(provider, &store).unwrap();
    assert_eq!(found("openai").unwrap().expose(), "key-1");
    for provider in ["groq", "ollama", "9router", "custom"] {
        assert!(found(provider).is_none(), "{provider}");
    }
}
