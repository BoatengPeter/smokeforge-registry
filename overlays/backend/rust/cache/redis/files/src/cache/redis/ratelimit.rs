use std::{
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use redis::Script;

use super::RedisCache;
use crate::ratelimit::{Decision, Memory, Policy, Store, StoreError};

/// Keeps a slow Redis from eating into the request budget.
const TIMEOUT: Duration = Duration::from_millis(250);

/// The wait between two attempts to reach Redis at first, and at most.
const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(10);

/// GCRA in one atomic step on the Redis clock, so instances with skewed clocks
/// share one limit. Times are microseconds.
static TAKE: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        r"
local time = redis.call('TIME')
local now = tonumber(time[1]) * 1000000 + tonumber(time[2])
local interval = tonumber(ARGV[1])
local window = interval * tonumber(ARGV[2])
local full = tonumber(redis.call('GET', KEYS[1]) or now)
if full < now then full = now end
local next = full + interval
local wait = next - window - now
if wait > 0 then
  return {0, 0, wait, full - now}
end
redis.call('SET', KEYS[1], string.format('%.0f', next), 'PX', math.ceil((next - now) / 1000))
return {1, math.floor((window - (next - now)) / interval), 0, next - now}
",
    )
});

#[async_trait]
impl Store for RedisCache {
    async fn take(&self, key: &str, policy: &Policy) -> Result<Decision, StoreError> {
        let interval = u64::try_from(policy.interval().as_micros())
            .unwrap_or(u64::MAX)
            .max(1);
        let mut connection = self.connection.clone().within(TIMEOUT);
        let mut invocation = TAKE.key(self.key(&format!("ratelimit:{key}")));
        invocation.arg(interval).arg(policy.burst);

        let (allowed, remaining, retry_after, reset_after): (u8, u32, u64, u64) = invocation
            .invoke_async(&mut connection)
            .await
            .map_err(|error| StoreError::Failed(error.to_string()))?;

        Ok(Decision {
            allowed: allowed == 1,
            limit: policy.burst,
            remaining,
            retry_after: Duration::from_micros(retry_after),
            reset_after: Duration::from_micros(reset_after),
        })
    }
}

/// Rate limits shared through Redis. Until Redis has answered for the first time
/// they are in-process, and a background task keeps trying to reach it. A later
/// outage is the business of the limiter, which lets requests through.
pub struct SharedLimits {
    redis: RedisCache,
    answered: Arc<AtomicBool>,
    memory: Memory,
}

impl SharedLimits {
    /// Waits at most `timeout` for Redis, and does not fail without it.
    pub async fn start(redis: RedisCache, timeout: Duration) -> Self {
        let answered = Arc::new(AtomicBool::new(false));

        match redis.within(timeout).ping().await {
            Ok(()) => answered.store(true, Ordering::Release),
            Err(error) => {
                tracing::warn!(%error, "cache unavailable; rate limits are in-process until it answers");
                tokio::spawn(wait_for(redis.clone(), timeout, Arc::clone(&answered)));
            }
        }

        Self {
            redis,
            answered,
            memory: Memory::default(),
        }
    }
}

async fn wait_for(redis: RedisCache, timeout: Duration, answered: Arc<AtomicBool>) {
    let mut wait = RETRY_MIN;

    loop {
        tokio::time::sleep(wait).await;
        if redis.within(timeout).ping().await.is_ok() {
            break;
        }
        wait = (wait * 2).min(RETRY_MAX);
    }

    answered.store(true, Ordering::Release);
    tracing::info!("cache available; rate limits are shared");
}

#[async_trait]
impl Store for SharedLimits {
    async fn take(&self, key: &str, policy: &Policy) -> Result<Decision, StoreError> {
        if self.answered.load(Ordering::Acquire) {
            return self.redis.take(key, policy).await;
        }

        self.memory
            .take(key, policy)
            .await
            .and_then(|decision| Err(StoreError::Fallback(decision)))
    }
}
