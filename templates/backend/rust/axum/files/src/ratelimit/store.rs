use std::{
    collections::HashMap,
    hash::{BuildHasher, RandomState},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use thiserror::Error;
use tokio::time::Instant;

const SHARDS: usize = 64;
const MAX_SHARD_ENTRIES: usize = 1024;
const BREAKER_THRESHOLD: u32 = 5;
const BREAKER_COOLDOWN: Duration = Duration::from_secs(10);

/// One named limit: `per_second` requests with bursts up to `burst`.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    pub name: &'static str,
    pub per_second: f64,
    pub burst: u32,
}

impl Policy {
    /// Reports whether the policy limits anything.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.per_second > 0.0 && self.burst > 0
    }

    /// Time one request takes to be replenished.
    #[must_use]
    pub fn interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.per_second)
    }
}

/// State of a bucket after one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub allowed: bool,
    pub limit: u32,
    pub remaining: u32,
    pub retry_after: Duration,
    pub reset_after: Duration,
}

/// Rate limit store failure.
#[derive(Debug, Error)]
pub enum StoreError {
    /// The breaker is open and the store was not called.
    #[error("rate limit store unavailable")]
    Unavailable,
    /// The store was called and failed.
    #[error("rate limit store: {0}")]
    Failed(String),
    /// The shared store has not been reachable yet, and in-process limits decided
    /// instead. The request follows the decision, and the outage is counted.
    #[error("rate limit store not reachable yet; limits are in-process")]
    Fallback(Decision),
}

/// Takes one request from the bucket identified by `key`.
#[async_trait]
pub trait Store: Send + Sync {
    async fn take(&self, key: &str, policy: &Policy) -> Result<Decision, StoreError>;
}

/// A bounded in-process store for a single instance.
pub struct Memory {
    hasher: RandomState,
    shards: Vec<Mutex<HashMap<String, Instant>>>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            hasher: RandomState::new(),
            shards: (0..SHARDS).map(|_| Mutex::default()).collect(),
        }
    }
}

#[async_trait]
impl Store for Memory {
    async fn take(&self, key: &str, policy: &Policy) -> Result<Decision, StoreError> {
        let now = Instant::now();
        let index = (self.hasher.hash_one(key) % SHARDS as u64) as usize;
        let mut entries = self.shards[index]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);

        // Only this shard is locked, and it never holds more than its cap.
        if entries.len() >= MAX_SHARD_ENTRIES && !entries.contains_key(key) {
            entries.retain(|_, full| *full > now);

            if entries.len() >= MAX_SHARD_ENTRIES
                && let Some(victim) = entries.keys().next().cloned()
            {
                entries.remove(&victim);
            }
        }

        let interval = policy.interval();
        let window = interval * policy.burst;
        let full = entries.get(key).map_or(now, |full| (*full).max(now));
        let next = full + interval;

        if next > now + window {
            return Ok(Decision {
                allowed: false,
                limit: policy.burst,
                remaining: 0,
                retry_after: next - (now + window),
                reset_after: full - now,
            });
        }

        entries.insert(key.to_owned(), next);

        let used = next - now;
        let remaining = (window - used).as_nanos() / interval.as_nanos().max(1);

        Ok(Decision {
            allowed: true,
            limit: policy.burst,
            remaining: u32::try_from(remaining).unwrap_or(policy.burst),
            retry_after: Duration::ZERO,
            reset_after: used,
        })
    }
}

#[derive(Default)]
struct BreakerState {
    failures: u32,
    open_until: Option<Instant>,
}

/// Stops calling a failing store for a cooldown, so an outage does not add the
/// store's timeout to every request.
pub struct Breaker {
    store: Arc<dyn Store>,
    state: Mutex<BreakerState>,
}

impl Breaker {
    /// Wraps `store` with a circuit breaker.
    #[must_use]
    pub fn new(store: Arc<dyn Store>) -> Self {
        Self {
            store,
            state: Mutex::default(),
        }
    }

    /// Lets a single probe through once the cooldown has passed.
    fn admit(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.failures < BREAKER_THRESHOLD {
            return true;
        }

        let now = Instant::now();
        if state.open_until.is_some_and(|until| now < until) {
            return false;
        }

        state.open_until = Some(now + BREAKER_COOLDOWN);

        true
    }

    fn record(&self, failed: bool) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if failed {
            state.failures = state.failures.saturating_add(1);
            state.open_until = Some(Instant::now() + BREAKER_COOLDOWN);
        } else {
            *state = BreakerState::default();
        }
    }
}

#[async_trait]
impl Store for Breaker {
    async fn take(&self, key: &str, policy: &Policy) -> Result<Decision, StoreError> {
        if !self.admit() {
            return Err(StoreError::Unavailable);
        }

        let result = self.store.take(key, policy).await;
        // A fallback has cost nothing, so there is no reason to stop calling.
        self.record(matches!(result, Err(StoreError::Failed(_))));

        result
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[derive(Default)]
    struct Failing(AtomicU32);

    #[async_trait]
    impl Store for Failing {
        async fn take(&self, _: &str, _: &Policy) -> Result<Decision, StoreError> {
            self.0.fetch_add(1, Ordering::Relaxed);

            Err(StoreError::Failed("down".to_owned()))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn memory_follows_the_configured_rate() {
        let store = Memory::default();
        let policy = Policy {
            name: "test",
            per_second: 20.0,
            burst: 5,
        };

        for remaining in (0..5).rev() {
            let decision = store.take("client", &policy).await.unwrap();
            assert!(decision.allowed);
            assert_eq!(decision.remaining, remaining);
        }

        let limited = store.take("client", &policy).await.unwrap();
        assert!(!limited.allowed);
        assert_eq!(limited.retry_after, Duration::from_millis(50));
        assert_eq!(limited.reset_after, Duration::from_millis(250));

        let mut allowed = 0;
        for _ in 0..1000 {
            tokio::time::advance(Duration::from_millis(1)).await;
            allowed += u32::from(store.take("client", &policy).await.unwrap().allowed);
        }
        assert_eq!(allowed, 20);
    }

    #[tokio::test(start_paused = true)]
    async fn memory_is_bounded() {
        let store = Memory::default();
        let policy = Policy {
            name: "test",
            per_second: 1.0,
            burst: 1,
        };

        for index in 0..100_000 {
            store.take(&index.to_string(), &policy).await.unwrap();
        }

        let size: usize = store.shards.iter().map(|s| s.lock().unwrap().len()).sum();
        assert!(size <= SHARDS * MAX_SHARD_ENTRIES);
    }

    struct NotReachableYet(Memory);

    #[async_trait]
    impl Store for NotReachableYet {
        async fn take(&self, key: &str, policy: &Policy) -> Result<Decision, StoreError> {
            self.0
                .take(key, policy)
                .await
                .and_then(|decision| Err(StoreError::Fallback(decision)))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn breaker_never_opens_for_in_process_decisions() {
        let breaker = Breaker::new(Arc::new(NotReachableYet(Memory::default())));
        let policy = Policy {
            name: "test",
            per_second: 1.0,
            burst: 2,
        };

        for request in 0..3 * BREAKER_THRESHOLD {
            let Err(StoreError::Fallback(decision)) = breaker.take("client", &policy).await else {
                panic!("want an in-process decision");
            };
            assert_eq!(decision.allowed, request < 2);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn breaker_stops_calling_a_failed_store() {
        let store = Arc::new(Failing::default());
        let breaker = Breaker::new(store.clone());
        let policy = Policy {
            name: "test",
            per_second: 1.0,
            burst: 1,
        };

        for _ in 0..50 {
            assert!(breaker.take("client", &policy).await.is_err());
        }
        assert_eq!(store.0.load(Ordering::Relaxed), BREAKER_THRESHOLD);

        tokio::time::advance(BREAKER_COOLDOWN).await;
        let _ = breaker.take("client", &policy).await;
        assert_eq!(store.0.load(Ordering::Relaxed), BREAKER_THRESHOLD + 1);
    }
}
