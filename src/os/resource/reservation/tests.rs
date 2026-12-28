use super::*;
use crate::os::platform::capabilities::Support;
use crate::os::platform::profile::{AcceleratorKind, MemoryModelKind};
use crate::os::resource::topology::AcceleratorTopology;

fn topology() -> ResourceTopology {
    ResourceTopology {
        schema_version: 1,
        os: "macos".into(),
        arch: "aarch64".into(),
        cpu_logical_cores: 10,
        cpu_physical_cores: Some(10),
        memory_total_bytes: Some(16 * 1024u64.pow(3)),
        memory_model: MemoryModelKind::Unified,
        accelerators: vec![AcceleratorTopology {
            name: "Apple M4".into(),
            kind: AcceleratorKind::Gpu,
            memory_model: MemoryModelKind::Unified,
            dedicated_memory_bytes: None,
            telemetry_available: false,
        }],
        process_containment: Support::Supported,
        accelerator_telemetry: Support::Unknown,
    }
}

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn request(cpu_cores: Option<usize>) -> ReserveRequest {
    ReserveRequest {
        actor: "agent-1".into(),
        cpu_cores,
        memory_bytes: None,
        accelerator_name: None,
        ttl_secs: None,
        reason: "test".into(),
        allow_overcommit: false,
    }
}

#[test]
fn rejects_a_dimensionless_reservation() {
    let result = reserve_against(&[], &topology(), &request(None), now());
    assert!(result.is_err());
}

#[test]
fn rejects_overcommit_by_default() {
    let result = reserve_against(&[], &topology(), &request(Some(11)), now());
    assert!(result.unwrap_err().to_string().contains("overcommit"));
}

#[test]
fn allows_overcommit_when_explicitly_permitted() {
    let mut req = request(Some(11));
    req.allow_overcommit = true;
    let result = reserve_against(&[], &topology(), &req, now());
    assert!(result.is_ok());
}

#[test]
fn accumulates_existing_active_reservations_before_checking_capacity() {
    let mut first = request(Some(6));
    first.reason = "first".into();
    let existing = reserve_against(&[], &topology(), &first, now()).unwrap();
    let mut second = request(Some(5));
    second.actor = "agent-2".into();
    second.reason = "second".into();
    let result = reserve_against(&[existing], &topology(), &second, now());
    assert!(result.unwrap_err().to_string().contains("overcommit"));
}

#[test]
fn expired_reservations_do_not_count_toward_capacity() {
    let expired = Reservation {
        id: "expired".into(),
        actor: "agent-1".into(),
        cpu_cores: Some(8),
        memory_bytes: None,
        accelerator_name: None,
        created_at: now().to_rfc3339(),
        expires_at: Some((now() - Duration::seconds(10)).to_rfc3339()),
        reason: "stale".into(),
    };
    assert!(!is_active(&expired, now()).unwrap());
    // reserve_against itself trusts its caller to have already
    // filtered — that filtering is `reserve()`'s job, tested via
    // `is_active` directly here since `reserve()` touches disk.
}

#[test]
fn unknown_memory_capacity_requires_explicit_overcommit() {
    let mut open_topology = topology();
    open_topology.memory_total_bytes = None;
    let mut req = request(None);
    req.memory_bytes = Some(u64::MAX);
    let result = reserve_against(&[], &open_topology, &req, now());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("requires a known capacity"));
    req.allow_overcommit = true;
    assert!(reserve_against(&[], &open_topology, &req, now()).is_ok());
}

#[test]
fn accelerator_reservation_requires_a_present_accelerator() {
    let mut req = request(None);
    req.accelerator_name = Some("nonexistent-gpu".into());
    let result = reserve_against(&[], &topology(), &req, now());
    assert!(result.unwrap_err().to_string().contains("not present"));
}

#[test]
fn ttl_produces_a_future_expiry_timestamp() {
    let mut req = request(Some(1));
    req.ttl_secs = Some(60);
    let reservation = reserve_against(&[], &topology(), &req, now()).unwrap();
    let expiry = DateTime::parse_from_rfc3339(reservation.expires_at.as_ref().unwrap()).unwrap();
    assert!(expiry.with_timezone(&Utc) > now());
}

#[test]
fn invalid_or_unrepresentable_ttl_is_rejected() {
    for ttl in [0, -1, i64::MAX, 400_000_000_000] {
        let mut req = request(Some(1));
        req.ttl_secs = Some(ttl);
        assert!(reserve_against(&[], &topology(), &req, now()).is_err());
    }
}

#[test]
fn reserved_totals_cannot_overflow_and_reopen_capacity() {
    let mut large = request(Some(usize::MAX));
    large.memory_bytes = Some(u64::MAX);
    large.allow_overcommit = true;
    let entry = reserve_against(&[], &topology(), &large, now()).unwrap();
    assert_eq!(
        reserved_totals(&[entry.clone(), entry.clone()]),
        (usize::MAX, u64::MAX)
    );
    assert!(reserve_against(&[entry], &topology(), &request(Some(1)), now()).is_err());
}

#[test]
fn named_accelerator_requires_an_available_grant() {
    let mut req = request(None);
    req.accelerator_name = Some("Apple M4".into());
    let grant = reserve_against(&[], &topology(), &req, now()).unwrap();
    assert!(reserve_against(std::slice::from_ref(&grant), &topology(), &req, now()).is_err());
    req.allow_overcommit = true;
    assert!(reserve_against(&[grant], &topology(), &req, now()).is_ok());
}

#[cfg(any(unix, windows))]
#[test]
fn store_operations_use_injected_time_and_reject_corrupt_expirations() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut req = request(Some(9));
    req.ttl_secs = Some(1);
    let reservation = reserve_at(root, &topology(), &req, now()).unwrap();
    assert_eq!(
        list_at(root, now()).unwrap(),
        std::slice::from_ref(&reservation)
    );
    assert!(list_at(root, now() + Duration::seconds(1))
        .unwrap()
        .is_empty());
    let store = Store::open(root, false).unwrap().unwrap();
    let mut corrupt = reservation.clone();
    corrupt.expires_at = Some("invalid".into());
    store.persist(&[corrupt.clone()]).unwrap();
    assert!(list_at(root, now()).is_err());
    assert!(reserve_at(root, &topology(), &req, now()).is_err());
    assert_eq!(store.load().unwrap(), [corrupt]);
    release(root, &reservation.id).unwrap();
    assert!(list_at(root, now()).unwrap().is_empty());
}

#[cfg(any(unix, windows))]
#[test]
fn a_busy_store_refuses_mutation_without_losing_existing_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let reservation = reserve_at(root, &topology(), &request(Some(6)), now()).unwrap();
    let store = Store::open(root, false).unwrap().unwrap();
    let lock = store.lock().unwrap();
    assert!(reserve_at(root, &topology(), &request(Some(4)), now()).is_err());
    assert!(release(root, &reservation.id).is_err());
    assert_eq!(
        list_at(root, now()).unwrap(),
        std::slice::from_ref(&reservation)
    );
    drop(lock);
    reserve_at(root, &topology(), &request(Some(4)), now()).unwrap();
    assert!(reserve_at(root, &topology(), &request(Some(1)), now()).is_err());
    assert_eq!(list_at(root, now()).unwrap().len(), 2);
}

#[cfg(unix)]
#[test]
fn symlinked_store_directories_and_files_fail_closed() {
    use std::{fs, os::unix::fs::symlink};

    let temp = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let root = temp.path();
    let outside = target.path().join("stand-in.json");
    fs::write(&outside, "[]").unwrap();

    symlink(target.path(), root.join(".yana-ai")).unwrap();
    assert!(list_at(root, now()).is_err());
    assert!(reserve_at(root, &topology(), &request(Some(1)), now()).is_err());

    let another = tempfile::tempdir().unwrap();
    let directory = another.path().join(".yana-ai/os");
    fs::create_dir_all(&directory).unwrap();
    symlink(&outside, directory.join("resource-reservations.json")).unwrap();
    assert!(list_at(another.path(), now()).is_err());
    assert!(reserve_at(another.path(), &topology(), &request(Some(1)), now()).is_err());
    assert_eq!(fs::read_to_string(outside).unwrap(), "[]");
}
