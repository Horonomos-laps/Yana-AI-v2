//! Real threads, each opening the lock file itself, so the lock serializes them as it would
//! separate processes.

use super::*;
use std::sync::Barrier;
use std::thread;

#[test]
fn a_budget_of_one_is_spent_once_by_eight_callers() {
    let fx = Fixture::new();
    fx.grant(Some(1));
    let barrier = Barrier::new(8);
    let allowed = thread::scope(|scope| {
        let callers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    fx.consume(AGENT, "cargo test").is_some()
                })
            })
            .collect();
        callers
            .into_iter()
            .map(|caller| caller.join().unwrap())
            .filter(|allowed| *allowed)
            .count()
    });
    assert_eq!(allowed, 1);
    assert_eq!(fx.leases().len(), 1);
    assert_eq!(fx.leases()[0].remaining, Some(0));
}

#[test]
fn concurrent_grants_are_all_kept() {
    let fx = Fixture::new();
    let barrier = Barrier::new(6);
    thread::scope(|scope| {
        for index in 0..6 {
            let (fx, barrier) = (&fx, &barrier);
            scope.spawn(move || {
                barrier.wait();
                let subject = format!("agent:worker-{index}");
                fx.store()
                    .grant(request(&subject, &["cargo test"], &[]))
                    .unwrap();
            });
        }
    });
    let mut subjects: Vec<_> = fx.leases().into_iter().map(|l| l.subject).collect();
    subjects.sort();
    subjects.dedup();
    assert_eq!(subjects.len(), 6);
}

#[test]
fn a_revoke_is_never_lost_to_a_concurrent_use() {
    let fx = Fixture::new();
    let granted = fx.grant(Some(5));
    let barrier = Barrier::new(2);
    thread::scope(|scope| {
        scope.spawn(|| {
            barrier.wait();
            fx.store().revoke(&granted.id).unwrap();
        });
        scope.spawn(|| {
            barrier.wait();
            fx.consume(AGENT, "cargo test");
        });
    });
    assert_eq!(fx.leases().len(), 1);
    assert!(fx.leases()[0].revoked);
    assert!(fx.consume(AGENT, "cargo test").is_none());
}
