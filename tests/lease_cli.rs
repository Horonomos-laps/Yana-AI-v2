#![cfg(feature = "yana-rt")]

#[path = "lease_cli/list.rs"]
mod list;
#[path = "lease_cli/revoke.rs"]
mod revoke;
#[path = "lease_cli/revoke_lock.rs"]
mod revoke_lock;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use tempfile::TempDir;
use yana_guard::flock_v1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Store {
    Project,
    Person,
    App,
}

impl Store {
    const ALL: [Self; 3] = [Self::Project, Self::Person, Self::App];

    fn id(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Person => "person",
            Self::App => "app",
        }
    }

    fn warning(self) -> &'static str {
        match self {
            Self::Project => "[lease] could not read this folder's leases",
            Self::Person => "[lease] could not read the answers a person remembered",
            Self::App => "[lease] could not read the grants given to the app",
        }
    }
}

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    trust: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("repo");
        fs::create_dir(&root).unwrap();
        Self {
            _temp: temp,
            root,
            trust: base.join("trust"),
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_yana-rt"));
        command
            .env_clear()
            .env("YANA_TRUST_DIR", &self.trust)
            .current_dir(&self.root)
            .arg("lease");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn path(&self, store: Store) -> PathBuf {
        let directory = match store {
            Store::Project => return self.root.join(".yana-ai/leases.json"),
            Store::Person => "human-grants",
            Store::App => "app-grants",
        };
        let hash = Sha256::digest(self.root.to_string_lossy().as_bytes());
        let filename: String = hash[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.trust.join(directory).join(format!("{filename}.json"))
    }

    fn write(&self, store: Store, leases: &[Value]) {
        let path = self.path(store);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_string(leases).unwrap()).unwrap();
    }

    fn read(&self, store: Store) -> Vec<Value> {
        serde_json::from_slice(&fs::read(self.path(store)).unwrap()).unwrap()
    }

    fn populate(&self) -> Vec<Value> {
        Store::ALL
            .into_iter()
            .map(|store| {
                let lease = self.lease(store.id());
                self.write(store, std::slice::from_ref(&lease));
                lease
            })
            .collect()
    }

    fn lease(&self, id: &str) -> Value {
        json!({
            "id": id,
            "subject": "agent:test",
            "capability": "command.execute",
            "repo_root": self.root,
            "allow": ["cargo test", "cargo clippy"],
            "deny": ["cargo publish"],
            "issued_by": "human",
            "issued_at": "2020-01-01T00:00:00Z",
            "expires_at": "2999-01-01T00:00:00Z",
            "invocation_budget": 5,
            "remaining": 2,
            "revoked": false,
            "parent_lease_id": "parent",
        })
    }

    fn marker(&self) -> PathBuf {
        self.root.join(flock_v1::PROTOCOL_FILE)
    }

    fn write_marker(&self) {
        let marker = self.marker();
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(marker, flock_v1::PROTOCOL_VERSION).unwrap();
    }
}

fn success(output: &Output, expected: &str) {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    assert!(output.stderr.is_empty(), "{output:?}");
}

fn failure(output: &Output) -> &str {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let error = std::str::from_utf8(&output.stderr).unwrap();
    assert!(!error.contains("flock-v1"), "{error}");
    assert!(!error.contains("--personal"), "{error}");
    error
}

#[test]
fn parser_accepts_only_list_and_revoke_and_does_not_echo_bad_input() {
    let fx = Fixture::new();
    let unknown = "synthetic-value-must-not-echo";
    for args in [
        &[][..],
        &["grant", unknown],
        &[unknown],
        &["list", unknown],
        &["list", "--synthetic-value-must-not-echo"],
        &["revoke"],
        &["revoke", "project", unknown],
    ] {
        let output = fx.run(args);
        let error = failure(&output);
        assert!(error.starts_with("Usage:"));
        assert!(error.contains("yana-rt lease list [--json]"));
        assert!(error.contains("yana-rt lease revoke <id> [--json]"));
        assert!(!error.contains(unknown));
        assert!(!error.contains("grant"));
    }
    let help = fx.run(&["--help"]);
    let text = String::from_utf8(help.stdout).unwrap();
    assert_eq!(help.status.code(), Some(0));
    assert!(text.contains("list") && text.contains("revoke") && !text.contains("grant"));
}
