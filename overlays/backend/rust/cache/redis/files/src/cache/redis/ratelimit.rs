use std::{sync::LazyLock, time::Duration};

use async_trait::async_trait;
use redis::Script;

use super::RedisCache;
use crate::ratelimit::{Decision, Policy, Store, StoreError};

/// Keeps a slow Redis from eating into the request budget.
const TIMEOUT: Duration = Duration::from_millis(250);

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
        let mut connection = self.connection.clone();
        let mut invocation = TAKE.key(self.key(&format!("ratelimit:{key}")));
        invocation.arg(interval).arg(policy.burst);

        let (allowed, remaining, retry_after, reset_after): (u8, u32, u64, u64) =
            tokio::time::timeout(TIMEOUT, invocation.invoke_async(&mut connection))
                .await
                .map_err(|_| StoreError::Failed("timed out".to_owned()))?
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
