use super::store::LOCK_KEY;
use super::*;
use crate::flock_v1;
use std::fs;
use std::path::Path;

mod concurrency;
mod delegation;
mod exact;
mod matching;
mod storage;

const AGENT: &str = "agent:test-fixer";
const PERSON: &str = "human-grant:s1";
const RUN: &str = "command.execute";

/// A project with the lock protocol marker, and a trust folder next to it.
struct Fixture {
    outer: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("repo");
        let marker = root.join(flock_v1::PROTOCOL_FILE);
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(marker, flock_v1::PROTOCOL_VERSION).unwrap();
        Self { outer, root }
    }

    fn store(&self) -> LeaseStore {
        LeaseStore::for_root(&self.root)
    }

    fn leases(&self) -> Vec<Lease> {
        self.store().list().unwrap()
    }

    fn write(&self, leases: &[Lease]) {
        let file = self.root.join(".yana-ai/leases.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, serde_json::to_vec(leases).unwrap()).unwrap();
    }

    fn grant(&self, budget: Option<u32>) -> Lease {
        let request = GrantRequest {
            invocation_budget: budget,
            ..request(AGENT, &["cargo test", "cargo clippy"], &["git push"])
        };
        self.store().grant(request).unwrap()
    }

    fn grant_child(&self, allow: &[&str], parent: &Lease, budget: Option<u32>) -> Lease {
        let request = GrantRequest {
            invocation_budget: budget,
            parent_lease_id: Some(parent.id.clone()),
            ..request("agent:worker-1", allow, &[])
        };
        self.store().grant(request).unwrap()
    }

    fn consume(&self, subject: &str, command: &str) -> Option<String> {
        self.store()
            .try_consume_matching(subject, RUN, &self.root, Some(command))
            .unwrap()
    }

    fn miss(&self, subject: &str, command: Option<&str>) -> String {
        self.store()
            .explain_miss(subject, RUN, &self.root, command)
            .unwrap()
    }
}

fn request(subject: &str, allow: &[&str], deny: &[&str]) -> GrantRequest {
    let owned = |entries: &[&str]| entries.iter().map(|entry| entry.to_string()).collect();
    GrantRequest {
        subject: subject.into(),
        capability: RUN.into(),
        allow: owned(allow),
        deny: owned(deny),
        issued_by: "human".into(),
        expires_in_minutes: 20,
        ..GrantRequest::default()
    }
}
