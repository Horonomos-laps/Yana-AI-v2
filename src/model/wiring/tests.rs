use super::*;
use crate::model::test_provider::TestProvider;
use std::sync::Mutex;
use std::time::Instant;

struct FixedClock(Instant);

impl Clock for FixedClock {
    fn now(&self) -> Instant {
        self.0
    }
}

fn fixed_clock() -> Arc<dyn Clock> {
    Arc::new(FixedClock(Instant::now()))
}

fn no_select(_: &str) -> Result<Arc<dyn ChatProvider>, String> {
    panic!("no provider selection expected")
}

fn no_wait(_: Duration) {
    panic!("no inline wait expected")
}

fn call(wired: &Wiring) -> anyhow::Result<Vec<String>> {
    let mut chunks = Vec::new();
    wired
        .provider
        .stream_chat(Some("caller-key"), "model", None, &[], &[], &mut |chunk| {
            chunks.push(chunk.to_owned());
            Ok(())
        })?;
    Ok(chunks)
}

#[test]
fn lone_primary_key_and_blank_pool_keep_the_primary_unchanged() {
    let primary: Arc<dyn ChatProvider> =
        Arc::new(TestProvider::new("anthropic", "ANTHROPIC_API_KEY"));
    let wiring = assemble(
        primary.clone(),
        &[],
        &no_select,
        &|name| match name {
            "ANTHROPIC_API_KEY_POOL" => Some(" ".into()),
            _ => panic!("primary single key is supplied by the caller"),
        },
        fixed_clock(),
        no_wait,
    );
    assert!(Arc::ptr_eq(&wiring.provider, &primary));
    assert!(wiring.notes.is_empty());
    assert!(!wiring.revalidate_fallback(0).unwrap());
}

#[test]
fn primary_key_resolution_prefers_the_single_key_and_supports_pool_only() {
    let from = |name: &str| match name {
        "K" => Some(" single ".into()),
        "K_POOL" => Some("p1, p2".into()),
        _ => None,
    };
    let key = resolve_primary_key("K", &from).unwrap();
    assert_eq!(key.expose(), "single");
    let key =
        resolve_primary_key("K", &|name| (name == "K_POOL").then(|| "p1, p2".into())).unwrap();
    assert_eq!(key.expose(), "p1");
    assert!(resolve_primary_key("K", &|_| None).is_none());
    assert!(resolve_primary_key("", &|_| panic!("keyless provider lookup")).is_none());
}

#[test]
fn primary_pool_rotates_with_the_single_key_first() {
    let mut primary = TestProvider::new("anthropic", "ANTHROPIC_API_KEY");
    primary.status = Some(429);
    let primary = Arc::new(primary);
    let wiring = assemble(
        primary.clone(),
        &[],
        &no_select,
        &|name| match name {
            "ANTHROPIC_API_KEY" => Some("k1".into()),
            "ANTHROPIC_API_KEY_POOL" => Some("k2,k3".into()),
            _ => None,
        },
        fixed_clock(),
        no_wait,
    );
    assert!(call(&wiring).is_err());
    assert_eq!(
        primary.keys_seen(),
        ["k1", "k2", "k3"].map(|key| Some(key.to_owned()))
    );
}

#[test]
fn explicitly_configured_pool_without_keys_never_uses_the_caller_key() {
    let primary = Arc::new(TestProvider::new("anthropic", "ANTHROPIC_API_KEY"));
    let wiring = assemble(
        primary.clone(),
        &[],
        &no_select,
        &|name| (name == "ANTHROPIC_API_KEY_POOL").then(|| ", ,".into()),
        fixed_clock(),
        no_wait,
    );
    assert!(call(&wiring).is_err());
    assert!(primary.keys_seen().is_empty());
    assert!(wiring
        .notes
        .iter()
        .any(|note| note.contains("no usable key")));
}

#[test]
fn fallback_uses_its_own_trimmed_key_after_the_injected_wait() {
    let mut primary = TestProvider::new("anthropic", "ANTHROPIC_API_KEY");
    primary.status = Some(503);
    let primary = Arc::new(primary);
    let backup = Arc::new(TestProvider::new("openai", "OPENAI_API_KEY"));
    let waits = Arc::new(Mutex::new(Vec::new()));
    let observed = waits.clone();
    let reads = Mutex::new(Vec::new());
    let wiring = assemble(
        primary.clone(),
        &["openai".into()],
        &|_| Ok(backup.clone()),
        &|name| {
            reads.lock().unwrap().push(name.to_owned());
            (name == "OPENAI_API_KEY").then(|| " backup-key ".into())
        },
        fixed_clock(),
        move |wait| observed.lock().unwrap().push(wait),
    );
    assert_eq!(call(&wiring).unwrap(), ["openai"]);
    assert_eq!(
        primary.keys_seen(),
        [Some("caller-key".into()), Some("caller-key".into())]
    );
    assert_eq!(backup.keys_seen(), [Some("backup-key".into())]);
    assert_eq!(*waits.lock().unwrap(), [Duration::from_millis(500)]);
    assert_eq!(
        *reads.lock().unwrap(),
        [
            "OPENAI_API_KEY",
            "OPENAI_API_KEY_POOL",
            "ANTHROPIC_API_KEY_POOL"
        ]
    );
}

#[test]
fn fallback_pools_rotate_and_keyless_fallbacks_skip_environment_lookup() {
    let mut primary = TestProvider::new("anthropic", "ANTHROPIC_API_KEY");
    primary.status = Some(401);
    let mut backup = TestProvider::new("openai", "OPENAI_API_KEY");
    backup.status = Some(429);
    let backup = Arc::new(backup);
    let local = Arc::new(TestProvider::new("ollama", ""));
    let wiring = assemble(
        Arc::new(primary),
        &["openai".into(), "ollama".into()],
        &|name| match name {
            "openai" => Ok(backup.clone()),
            "ollama" => Ok(local.clone()),
            _ => panic!("unexpected provider"),
        },
        &|name| match name {
            "OPENAI_API_KEY_POOL" => Some("o1,o2".into()),
            "OPENAI_API_KEY" | "ANTHROPIC_API_KEY_POOL" => None,
            _ => panic!("unexpected lookup"),
        },
        fixed_clock(),
        no_wait,
    );
    assert_eq!(call(&wiring).unwrap(), ["ollama"]);
    assert_eq!(backup.keys_seen(), [Some("o1".into()), Some("o2".into())]);
    assert_eq!(local.keys_seen(), [None]);
    assert!(!wiring.revalidate_fallback(0).unwrap());
}

#[test]
fn skipped_routes_use_safe_notes_and_an_empty_chain_leaves_primary_untouched() {
    let primary: Arc<dyn ChatProvider> =
        Arc::new(TestProvider::new("anthropic", "ANTHROPIC_API_KEY"));
    let wiring = assemble(
        primary.clone(),
        &["opaque-key-input".into(), "openai".into(), "claude".into()],
        &|name| match name {
            "openai" => Ok(Arc::new(TestProvider::new("openai", "OPENAI_API_KEY"))),
            "claude" => Ok(Arc::new(TestProvider::new("claude", "ANTHROPIC_API_KEY"))),
            _ => Err(format!("selector reflected {name}")),
        },
        &|_| None,
        fixed_clock(),
        no_wait,
    );
    assert!(Arc::ptr_eq(&wiring.provider, &primary));
    let notes = wiring.notes.join(" ");
    assert!(notes.contains("fallback entry 1") && notes.contains("could not be selected"));
    assert!(notes.contains("OPENAI_API_KEY") && notes.contains("same as the primary"));
    assert!(!notes.contains("opaque-key-input"));
}

#[test]
fn owner_revalidation_targets_assembled_routes_and_alias_duplicates_are_skipped() {
    let mut primary = TestProvider::new("anthropic", "ANTHROPIC_API_KEY");
    primary.status = Some(401);
    let mut backup = TestProvider::new("xai", "XAI_API_KEY");
    backup.status = Some(403);
    let backup = Arc::new(backup);
    let wiring = assemble(
        Arc::new(primary),
        &["missing".into(), "xai".into(), "grok".into()],
        &|name| match name {
            "xai" => Ok(backup.clone()),
            "grok" => Ok(Arc::new(TestProvider::new("grok", "XAI_API_KEY"))),
            _ => Err("missing".into()),
        },
        &|name| (name == "XAI_API_KEY").then(|| "configured-key".into()),
        fixed_clock(),
        no_wait,
    );
    assert!(wiring
        .notes
        .iter()
        .any(|note| note.contains("listed more than once")));
    assert!(call(&wiring).is_err());
    assert!(call(&wiring).is_err());
    assert_eq!(backup.keys_seen().len(), 1);
    assert!(wiring.revalidate_fallback(0).unwrap());
    assert!(call(&wiring).is_err());
    assert_eq!(backup.keys_seen().len(), 2);
}
