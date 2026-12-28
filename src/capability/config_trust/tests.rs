use super::*;
use crate::capability::config_trust::{confirm, MissingConfig, MAX_CONFIG_BYTES};
use std::path::PathBuf;

#[path = "tests/confirmation.rs"]
mod confirmation;
#[path = "tests/leases.rs"]
mod leases;

const SEARCH: &str = r#"{"endpoint":"https://s.example/q"}"#;
const WEB: ConfigKind = ConfigKind::WebSearch;
const MCP: ConfigKind = ConfigKind::McpServers;

struct Fixture {
    outer: tempfile::TempDir,
    root: PathBuf,
    store: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("repo");
        let store = outer.path().join("trust-store");
        fs::create_dir_all(root.join(".yana-ai")).unwrap();
        let fixture = Self { outer, root, store };
        fixture.rewrite(WEB, SEARCH);
        fixture.rewrite(MCP, r#"{"servers":[]}"#);
        fixture.rewrite(ConfigKind::LspServers, r#"{"servers":[]}"#);
        fixture
    }

    fn rewrite(&self, kind: ConfigKind, text: &str) {
        fs::write(kind.path(&self.root), text).unwrap();
    }

    fn allow(&self, kind: ConfigKind) -> Result<bool> {
        let (_, hash) = read_config(&self.root, kind)?;
        allow_hash(&self.store, &self.root, kind, &hash)
    }

    fn trusted(&self, kind: ConfigKind) -> Result<Vec<u8>> {
        trusted_bytes(&self.store, &self.root, kind)
    }

    fn record_path(&self) -> PathBuf {
        record_path(&self.store, &self.root).unwrap()
    }
}

#[test]
fn a_configuration_nobody_confirmed_is_not_trusted() {
    let fx = Fixture::new();
    for kind in ConfigKind::ALL {
        let error = fx.trusted(kind).unwrap_err().to_string();
        assert!(error.contains("not trusted") && error.contains("never confirmed"));
        assert!(error.contains("yana-rt trust allow"));
    }
}

#[test]
fn the_first_confirmation_trusts_exactly_that_kind() {
    let fx = Fixture::new();
    assert!(fx.allow(WEB).unwrap());
    assert!(fx.trusted(WEB).is_ok());
    assert!(fx.trusted(MCP).is_err());
    assert!(!fx.allow(WEB).unwrap());
}

#[test]
fn any_change_to_the_content_must_be_confirmed_again() {
    let fx = Fixture::new();
    fx.allow(WEB).unwrap();
    for changed in [
        r#"{"endpoint":"https://other.example/q"}"#,
        r#"{"endpoint":"https://s.example/q" }"#,
        r#"{"endpoint":"https://s.example/q","max_results":3}"#,
    ] {
        fx.rewrite(WEB, changed);
        let error = fx.trusted(WEB).unwrap_err().to_string();
        assert!(
            error.contains("changed since it was confirmed"),
            "{changed}: {error}"
        );
    }
    fx.rewrite(WEB, SEARCH);
    assert!(fx.trusted(WEB).is_ok());
}

#[test]
fn the_same_content_in_another_repository_is_not_trusted() {
    let fx = Fixture::new();
    fx.allow(WEB).unwrap();
    let other = fx.outer.path().join("other-repo");
    let path = WEB.path(&other);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, SEARCH).unwrap();
    assert!(trusted_bytes(&fx.store, &other, WEB).is_err());
}

#[test]
fn a_deleted_or_damaged_store_means_not_trusted() {
    let fx = Fixture::new();
    fx.allow(WEB).unwrap();
    let record = fx.record_path();
    for broken in [
        "not json at all",
        r#"{"repo":"x","entries":{"web-search.json":123}}"#,
    ] {
        fs::write(&record, broken).unwrap();
        assert!(fx.trusted(WEB).is_err());
    }
    fs::remove_file(record).unwrap();
    assert!(fx.trusted(WEB).is_err());
    fs::remove_dir(&fx.store).unwrap();
    assert!(fx.trusted(WEB).is_err());
}

#[test]
fn a_missing_configuration_is_reported_as_missing() {
    let fx = Fixture::new();
    fs::remove_file(WEB.path(&fx.root)).unwrap();
    assert!(fx.trusted(WEB).unwrap_err().is::<MissingConfig>());
    assert!(fx.allow(WEB).is_err());
}

#[test]
fn a_trust_store_inside_the_repository_is_refused() {
    let fx = Fixture::new();
    let (_, hash) = read_config(&fx.root, WEB).unwrap();
    for inside in [fx.root.join(".yana-ai/trust"), fx.root.join("docs/a/b")] {
        assert!(allow_hash(&inside, &fx.root, WEB, &hash).is_err());
        assert!(trusted_bytes(&inside, &fx.root, WEB).is_err());
        assert!(!inside.exists());
    }
}

#[test]
fn the_trust_hash_is_of_the_exact_bytes() {
    let fx = Fixture::new();
    let (_, hash) = read_config(&fx.root, WEB).unwrap();
    assert_eq!(hash.len(), 64);
    fx.rewrite(WEB, &format!("{SEARCH}\n"));
    assert_ne!(hash, read_config(&fx.root, WEB).unwrap().1);
}

#[test]
fn kind_names_round_trip() {
    for kind in ConfigKind::ALL {
        assert_eq!(ConfigKind::parse(kind.label()), Some(kind));
    }
    assert_eq!(ConfigKind::parse("leases"), None);
}

#[test]
fn the_bytes_checked_are_the_bytes_returned() {
    let fx = Fixture::new();
    fx.allow(WEB).unwrap();
    assert_eq!(fx.trusted(WEB).unwrap(), SEARCH.as_bytes());
    fx.rewrite(WEB, "{}");
    assert!(fx.trusted(WEB).is_err());
}

#[test]
fn a_huge_file_is_refused() {
    let fx = Fixture::new();
    fx.rewrite(WEB, &" ".repeat(MAX_CONFIG_BYTES as usize + 1));
    assert_eq!(
        read_config(&fx.root, WEB).unwrap_err().to_string(),
        "web-search.json is larger than 65536 bytes"
    );
    assert!(fx.allow(WEB).is_err());
    fx.rewrite(WEB, &" ".repeat(MAX_CONFIG_BYTES as usize));
    assert!(read_config(&fx.root, WEB).is_ok());
}

#[cfg(unix)]
#[test]
fn a_fifo_or_directory_is_refused() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let fx = Fixture::new();
    let path = WEB.path(&fx.root);
    fs::remove_file(&path).unwrap();
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert_eq!(
        read_config(&fx.root, WEB).unwrap_err().to_string(),
        "web-search.json is not a regular file"
    );
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(read_config(&fx.root, WEB).is_err());
}

#[cfg(unix)]
#[test]
fn the_record_is_private_to_its_owner() {
    use std::os::unix::fs::PermissionsExt;

    let fx = Fixture::new();
    fx.allow(WEB).unwrap();
    let mode = fs::metadata(fx.record_path()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn revoking_what_was_never_trusted_changes_nothing() {
    let fx = Fixture::new();
    revoke(&fx.store, &fx.root, MCP).unwrap();
    assert!(!fx.record_path().exists());
}
