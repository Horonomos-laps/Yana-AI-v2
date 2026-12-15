use super::*;

fn active_root() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join(".claude/state")).unwrap();
    std::fs::write(root.path().join(PROTOCOL_FILE), PROTOCOL_VERSION).unwrap();
    root
}

#[test]
fn directory_lock_path_fails_loud() {
    let root = active_root();
    let identity = canonical_identity("key:state/directory.json", root.path()).unwrap();
    std::fs::create_dir_all(lock_path(root.path(), &identity)).unwrap();
    assert!(acquire(&identity, root.path(), Duration::ZERO).is_err());
}

#[test]
fn concurrent_acquire_serializes() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let root = active_root();
    let identity = canonical_identity("key:state/concurrent.json", root.path()).unwrap();
    let overlap_count = Arc::new(AtomicUsize::new(0));
    let inside_critical_section = Arc::new(AtomicUsize::new(0));

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let root = root.path().to_path_buf();
            let identity = identity.clone();
            let overlap_count = Arc::clone(&overlap_count);
            let inside_critical_section = Arc::clone(&inside_critical_section);
            std::thread::spawn(move || {
                with_lock(&identity, &root, Duration::from_secs(5), || {
                    if inside_critical_section.fetch_add(1, Ordering::SeqCst) != 0 {
                        overlap_count.fetch_add(1, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                    inside_critical_section.fetch_sub(1, Ordering::SeqCst);
                })
                .unwrap();
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    assert_eq!(
        overlap_count.load(Ordering::SeqCst),
        0,
        "two threads observed the critical section held concurrently -- \
         flock-v1's Windows lock did not actually exclude"
    );
}
