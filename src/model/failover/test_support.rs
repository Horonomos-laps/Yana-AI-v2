//! Scripted stand-ins and helpers shared by the failover tests. No network, no credentials.

use super::*;
use crate::model::provider_error::ProviderErrorKind;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use std::time::Instant;

#[derive(Clone)]
pub(super) enum Step {
    Ok(&'static str),
    Http(u16, &'static str),
    /// A failure that carries a `Retry-After` of this many seconds.
    HttpRetryAfter(u16, u64),
    HttpAfterOutput(u16),
    AuthAfterCallbackError,
    Untyped,
    ReflectKey(bool),
    ToolCalls,
}

/// Scripted stand-in for a real provider. No network, no credentials.
pub(super) struct Fake {
    name: &'static str,
    steps: Mutex<VecDeque<Step>>,
    then: Step,
    calls: AtomicUsize,
    pub(super) keys_seen: Mutex<Vec<Option<String>>>,
}

impl Fake {
    pub(super) fn new(name: &'static str, steps: Vec<Step>, then: Step) -> Arc<Self> {
        Arc::new(Self {
            name,
            steps: Mutex::new(steps.into()),
            then,
            calls: AtomicUsize::new(0),
            keys_seen: Mutex::new(Vec::new()),
        })
    }
    pub(super) fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ChatProvider for Fake {
    fn name(&self) -> &str {
        self.name
    }
    fn default_model(&self) -> &str {
        "fake-default"
    }
    fn requires_key(&self) -> bool {
        false
    }
    fn env_var(&self) -> &str {
        ""
    }
    fn list_models(&self, api_key: Option<&str>) -> Result<Vec<ModelInfo>> {
        match api_key {
            Some("invalid-on-list") => {
                Err(
                    ProviderError::from_http(self.name, 401, "reflected invalid-on-list", None)
                        .into(),
                )
            }
            Some("rejected-on-list") => {
                Err(
                    ProviderError::from_http(self.name, 403, "reflected rejected-on-list", None)
                        .into(),
                )
            }
            Some(key) => Err(anyhow::anyhow!("model list echoed {key}")),
            None => Ok(vec![ModelInfo::named(self.default_model())]),
        }
    }

    fn stream_chat(
        &self,
        api_key: Option<&str>,
        model: &str,
        _system: Option<&str>,
        _messages: &[ChatMessage],
        _tools: &[ToolSpec],
        on_chunk: &mut dyn FnMut(&str) -> Result<()>,
    ) -> Result<(ChatUsage, StreamOutcome)> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.keys_seen
            .lock()
            .unwrap()
            .push(api_key.map(str::to_string));
        let step = self
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| self.then.clone());
        match step {
            Step::Ok(text) => {
                on_chunk(&format!("{text}:{model}"))?;
                Ok((ChatUsage::default(), StreamOutcome::Text))
            }
            Step::Http(status, body) => Err(anyhow::Error::new(ProviderError::from_http(
                self.name, status, body, None,
            ))),
            Step::HttpRetryAfter(status, seconds) => Err(anyhow::Error::new(
                ProviderError::from_http(self.name, status, "", Some(Duration::from_secs(seconds))),
            )),
            Step::HttpAfterOutput(status) => {
                on_chunk("partial")?;
                Err(anyhow::Error::new(ProviderError::from_http(
                    self.name, status, "cut", None,
                )))
            }
            Step::AuthAfterCallbackError => {
                assert!(on_chunk("partial").is_err());
                Err(ProviderError::from_http(self.name, 403, "", None).into())
            }
            Step::ReflectKey(classified) => {
                let detail = format!("upstream echoed {}", api_key.unwrap_or_default());
                if classified {
                    let failure = ProviderError::from_http(self.name, 401, &detail, None);
                    Err(anyhow::Error::new(failure).context(detail))
                } else {
                    Err(anyhow::anyhow!(detail))
                }
            }
            Step::ToolCalls => Ok((ChatUsage::default(), StreamOutcome::ToolCalls(vec![]))),
            Step::Untyped => Err(anyhow::anyhow!("KEY_NOT_SET")),
        }
    }
}

pub(super) fn fast_policy(max_attempts: u32) -> FailoverPolicy {
    FailoverPolicy {
        max_attempts_per_route: max_attempts,
        retry_backoff: Duration::ZERO,
        ..FailoverPolicy::default()
    }
}

pub(super) fn route(provider: &Arc<Fake>, model: &str, key: Option<&str>) -> FallbackRoute {
    FallbackRoute {
        provider: provider.clone(),
        model: model.to_string(),
        api_key: key.map(Secret::new),
        pool: None,
    }
}

pub(super) fn key_pool(keys: &[&str]) -> Arc<CredentialPool> {
    Arc::new(CredentialPool::new(
        "TEST_KEY",
        keys.iter().map(|k| Secret::new(k)).collect(),
        ManualClock::new(),
    ))
}

pub(super) fn keys_seen(fake: &Fake) -> Vec<String> {
    fake.keys_seen
        .lock()
        .unwrap()
        .iter()
        .map(|k| k.clone().unwrap_or_default())
        .collect()
}

pub(super) fn run(router: &FailoverProvider) -> (Result<(ChatUsage, StreamOutcome)>, Vec<String>) {
    let mut chunks = Vec::new();
    let result = router.stream_chat(
        Some("caller-key"),
        "caller-model",
        None,
        &[],
        &[],
        &mut |c| {
            chunks.push(c.to_string());
            Ok(())
        },
    );
    (result, chunks)
}

pub(super) fn kind_of(error: &anyhow::Error) -> Option<ProviderErrorKind> {
    error.downcast_ref::<ProviderError>().map(|e| e.kind)
}

pub(super) struct ManualClock(Mutex<Instant>);

impl ManualClock {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Instant::now())))
    }

    pub(super) fn advance(&self, duration: Duration) {
        *self.0.lock().unwrap() += duration;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
}

pub(super) fn router(
    primary: Arc<dyn ChatProvider>,
    fallbacks: Vec<FallbackRoute>,
    policy: FailoverPolicy,
) -> FailoverProvider {
    let clock = ManualClock::new();
    FailoverProvider::new(primary, fallbacks, policy, clock.clone(), move |pause| {
        clock.advance(pause);
    })
}
