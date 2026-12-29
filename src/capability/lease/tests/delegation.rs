//! A child never exceeds its parent, whatever the child's own lists, budget and expiry say.

use super::*;

const WORKER: &str = "agent:worker-1";
const COORDINATOR: &str = "agent:coordinator";

fn parent(fx: &Fixture, allow: &[&str], deny: &[&str], budget: Option<u32>) -> Lease {
    let request = GrantRequest {
        invocation_budget: budget,
        ..request(COORDINATOR, allow, deny)
    };
    fx.store().grant(request).unwrap()
}

#[test]
fn a_child_cannot_escape_the_parents_lists() {
    let fx = Fixture::new();
    let parent = parent(&fx, &["cargo"], &["cargo publish"], None);
    fx.grant_child(&["cargo publish", "git"], &parent, None);
    assert!(fx.consume(WORKER, "cargo publish").is_none());
    assert!(fx.consume(WORKER, "git push").is_none());
    assert_eq!(
        fx.miss(WORKER, Some("cargo publish")),
        "a parent lease in the delegation chain no longer permits this call"
    );
}

#[test]
fn a_child_spends_the_parents_budget_too() {
    let fx = Fixture::new();
    let parent = parent(&fx, &["cargo test"], &[], Some(5));
    let child = fx.grant_child(&["cargo test"], &parent, Some(3));
    assert_eq!(fx.consume(WORKER, "cargo test"), Some(child.id));
    let remaining: Vec<_> = fx.leases().iter().map(|lease| lease.remaining).collect();
    assert_eq!(remaining, [Some(4), Some(2)]);
}

#[test]
fn an_exhausted_parent_cuts_off_the_child_and_costs_it_nothing() {
    let fx = Fixture::new();
    let parent = parent(&fx, &["cargo test"], &[], Some(1));
    fx.grant_child(&["cargo test"], &parent, Some(5));
    assert!(fx.consume(COORDINATOR, "cargo test").is_some());
    assert!(fx.consume(WORKER, "cargo test").is_none());
    assert_eq!(fx.leases()[1].remaining, Some(5));
}

#[test]
fn a_revoked_or_expired_parent_cuts_off_the_child() {
    let fx = Fixture::new();
    let parent = parent(&fx, &["cargo test"], &[], None);
    fx.grant_child(&["cargo test"], &parent, None);
    assert!(fx.consume(WORKER, "cargo test").is_some());

    let live = fx.leases();
    let mut expired = live.clone();
    expired[0].expires_at = Utc::now() - chrono::Duration::minutes(1);
    fx.write(&expired);
    assert!(fx.consume(WORKER, "cargo test").is_none());

    fx.write(&live);
    fx.store().revoke(&parent.id).unwrap();
    assert!(fx.consume(WORKER, "cargo test").is_none());
}

#[test]
fn a_missing_or_ambiguous_parent_cuts_off_the_child() {
    let fx = Fixture::new();
    let parent = parent(&fx, &["cargo test"], &[], None);
    fx.grant_child(&["cargo test"], &parent, None);
    let live = fx.leases();
    fx.write(&live[1..]);
    assert!(fx.consume(WORKER, "cargo test").is_none());
    // A second lease under the parent's id: which one was meant cannot be told.
    let mut doubled = live.clone();
    doubled.push(parent);
    fx.write(&doubled);
    assert!(fx.consume(WORKER, "cargo test").is_none());
    fx.write(&live);
    assert!(fx.consume(WORKER, "cargo test").is_some());
}

/// `count` leases, each delegated from the next one.
fn chain(fx: &Fixture, count: usize) -> Vec<Lease> {
    let template = parent(fx, &["cargo test"], &[], None);
    (0..count)
        .map(|index| Lease {
            id: format!("lease-{index}"),
            subject: format!("agent:{index}"),
            parent_lease_id: (index + 1 < count).then(|| format!("lease-{}", index + 1)),
            ..template.clone()
        })
        .collect()
}

#[test]
fn a_cycle_or_an_endless_chain_is_refused() {
    let fx = Fixture::new();
    fx.write(&chain(&fx, 8));
    assert!(fx.consume("agent:0", "cargo test").is_some());
    fx.write(&chain(&fx, 9));
    assert!(fx.consume("agent:0", "cargo test").is_none());

    let mut cycle = chain(&fx, 2);
    cycle[1].parent_lease_id = Some("lease-0".into());
    fx.write(&cycle);
    assert!(fx.consume("agent:0", "cargo test").is_none());
}
