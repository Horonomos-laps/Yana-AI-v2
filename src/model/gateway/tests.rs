use super::*;
use crate::model::credential_pool::Clock;
use crate::model::test_provider::TestProvider;
use std::fs;
use std::sync::Arc;
use std::time::Instant;

struct FixedClock(Instant);

impl Clock for FixedClock {
    fn now(&self) -> Instant {
        self.0
    }
}

#[test]
fn provider_uses_the_injected_runtime_and_circuit() {
    let mut backend = TestProvider::new("9router", "NINE_ROUTER_API_KEY");
    backend.runtime = RuntimeKind::Local;
    let mut circuit = CircuitBreaker::with_clock(Arc::new(FixedClock(Instant::now())));
    circuit.set_credential_valid(false);
    let stats = sample_stats(42).remove("anthropic").unwrap();
    let provider = Provider::new(&backend, circuit).with_stats(stats.clone());
    assert_eq!(provider.id, ProviderId::from("9router"));
    assert_eq!(provider.runtime_kind, RuntimeKind::Local);
    assert_eq!(provider.local_runtime, None);
    assert_eq!(provider.health_state(), ProviderHealthState::Disabled);
    assert_eq!(provider.stats, stats);
}

fn sample_stats(calls: u64) -> HashMap<String, ProviderStats> {
    HashMap::from([(
        "anthropic".into(),
        ProviderStats {
            total_calls: calls,
            total_failures: 3,
            last_success_ts: Some("2026-09-08T00:00:00Z".into()),
            last_failure_ts: None,
            quota: ProviderQuota {
                rpm_limit: Some(60),
                rpm_used: 12,
                quota_remaining: Some(1000.0),
                cost_usd_total: 1.23,
            },
        },
    )])
}

#[test]
fn missing_stats_default_and_saved_stats_round_trip() {
    let root = tempfile::tempdir().unwrap();
    assert!(load_stats(root.path()).unwrap().is_empty());
    let stats = sample_stats(42);
    save_stats(root.path(), &stats).unwrap();
    assert_eq!(load_stats(root.path()).unwrap(), stats);
}

#[test]
fn omitted_legacy_fields_default_and_rebuild_preserves_existing_history() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join(".yana-ai");
    fs::create_dir(&directory).unwrap();
    fs::write(
        directory.join("provider-stats.json"),
        r#"{"anthropic":{"total_calls":5,"total_failures":1},"removed":{}}"#,
    )
    .unwrap();
    let persisted = load_stats(root.path()).unwrap();
    assert_eq!(persisted["anthropic"].quota, ProviderQuota::default());
    let rebuilt = rebuild_stats(&["anthropic", "ollama", "anthropic"], persisted);
    assert_eq!(rebuilt.len(), 2);
    assert_eq!(rebuilt["anthropic"].total_calls, 5);
    assert_eq!(rebuilt["ollama"], ProviderStats::default());
    assert!(!rebuilt.contains_key("removed"));
}

#[test]
fn damaged_or_ambiguous_files_fail_closed() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join(".yana-ai");
    fs::create_dir(&directory).unwrap();
    for contents in [
        "",
        "{",
        "{}{}",
        "[]",
        r#"{"anthropic":[]}"#,
        r#"{"anthropic":{"quota":[]}}"#,
        r#"{"anthropic":{},"anthropic":{}}"#,
        r#"{"anthropic":{"total_calls":7,"total_calls":8}}"#,
        r#"{"anthropic":{"total_failures":1}}"#,
        r#"{"anthropic":{"counts":1}}"#,
        r#"{"anthropic":{"quota":{"cost_usd_total":-1}}}"#,
        r#"{"anthropic":{"quota":{"quota_remaining":1e999}}}"#,
    ] {
        fs::write(directory.join("provider-stats.json"), contents).unwrap();
        assert!(load_stats(root.path()).is_err(), "accepted {contents}");
    }
}

#[test]
fn invalid_in_memory_stats_cannot_overwrite_a_valid_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let stats = sample_stats(42);
    save_stats(root.path(), &stats).unwrap();
    let mut invalid = sample_stats(99);
    invalid.get_mut("anthropic").unwrap().quota.cost_usd_total = f64::NAN;
    assert!(save_stats(root.path(), &invalid).is_err());
    assert_eq!(load_stats(root.path()).unwrap(), stats);
}

#[test]
fn concurrent_saves_each_publish_a_complete_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let start = std::sync::Barrier::new(3);
    let first = sample_stats(42);
    let second = sample_stats(99);
    save_stats(path, &first).unwrap();
    std::thread::scope(|scope| {
        let save = |stats| {
            start.wait();
            save_stats(path, stats).unwrap();
        };
        for stats in [&first, &second] {
            scope.spawn(move || save(stats));
        }
        start.wait();
        let loaded = load_stats(path).unwrap();
        assert!(loaded == first || loaded == second);
    });
    let loaded = load_stats(path).unwrap();
    assert!(loaded == first || loaded == second);
    assert_eq!(fs::read_dir(path.join(".yana-ai")).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn stats_paths_reject_symlinks_and_the_old_temp_name_is_untouched() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let directory = root.path().join(".yana-ai");
    let destination = outside.path().join("provider-stats.json");
    fs::write(&destination, "{}").unwrap();
    let stats = sample_stats(99);
    symlink(outside.path(), &directory).unwrap();
    assert!(load_stats(root.path()).is_err());
    assert!(save_stats(root.path(), &stats).is_err());
    fs::remove_file(&directory).unwrap();

    fs::create_dir(&directory).unwrap();
    let path = directory.join("provider-stats.json");
    symlink(&destination, &path).unwrap();
    assert!(load_stats(root.path()).is_err());
    assert!(save_stats(root.path(), &stats).is_err());
    fs::remove_file(&path).unwrap();

    let old_temp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    symlink(&destination, &old_temp).unwrap();
    save_stats(root.path(), &stats).unwrap();
    assert_eq!(load_stats(root.path()).unwrap(), stats);
    assert_eq!(fs::read_to_string(destination).unwrap(), "{}");
    assert!(fs::symlink_metadata(old_temp).unwrap().is_symlink());
}
