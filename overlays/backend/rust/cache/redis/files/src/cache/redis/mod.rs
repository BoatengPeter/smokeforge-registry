//! Redis cache adapter.

use std::time::Duration;

use async_trait::async_trait;

mod ratelimit;
mod telemetry;

pub use ratelimit::SharedLimits;
pub use telemetry::Connection;

use super::{CacheError, Store};
use crate::config::Config;

/// A cloneable Redis cache handle.
#[derive(Clone)]
pub struct RedisCache {
    connection: Connection,
    prefix: String,
}

impl RedisCache {
    /// Connects, and fails when Redis cannot be reached.
    pub async fn connect(config: &Config) -> Result<Self, CacheError> {
        let connection = Connection::connect(client(config)?).await?;

        Ok(Self::new(connection, config))
    }

    /// Returns a cache that connects when it is first used, so the application
    /// starts without Redis and uses it as soon as it is reachable. Call it inside
    /// the Tokio runtime.
    pub fn lazy(config: &Config) -> Result<Self, CacheError> {
        Ok(Self::new(Connection::lazy(client(config)?)?, config))
    }

    fn new(connection: Connection, config: &Config) -> Self {
        Self {
            connection,
            prefix: config.redis_key_prefix.trim_end_matches(':').to_owned(),
        }
    }

    pub async fn get(&self, key: &str) -> Result<Option<String>, CacheError> {
        let key = self.key(key);
        let mut connection = self.connection.clone();

        Ok(redis::cmd("GET")
            .arg(key)
            .query_async::<Option<String>>(&mut connection)
            .await?)
    }

    pub async fn set(&self, key: &str, value: &str, ttl_seconds: u64) -> Result<(), CacheError> {
        let key = self.key(key);
        let mut connection = self.connection.clone();

        let _: () = redis::cmd("SET")
            .arg(key)
            .arg(value)
            .arg("EX")
            .arg(ttl_seconds.max(1))
            .query_async(&mut connection)
            .await?;

        Ok(())
    }

    pub async fn delete(&self, key: &str) -> Result<(), CacheError> {
        let key = self.key(key);
        let mut connection = self.connection.clone();

        let _: usize = redis::cmd("DEL")
            .arg(key)
            .query_async(&mut connection)
            .await?;

        Ok(())
    }

    pub async fn ping(&self) -> Result<(), CacheError> {
        let mut connection = self.connection.clone();
        let _: String = redis::cmd("PING").query_async(&mut connection).await?;

        Ok(())
    }

    /// A handle whose further commands share `budget`.
    fn within(&self, budget: Duration) -> Self {
        Self {
            connection: self.connection.clone().within(budget),
            prefix: self.prefix.clone(),
        }
    }

    fn key(&self, key: &str) -> String {
        if self.prefix.is_empty() {
            key.to_owned()
        } else {
            format!("{}:{key}", self.prefix)
        }
    }
}

fn client(config: &Config) -> Result<redis::Client, CacheError> {
    redis::Client::open(config.redis_url.as_str())
        .map_err(|error| CacheError::Encode(error.to_string()))
}

#[async_trait]
impl Store for RedisCache {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, CacheError> {
        let key = self.key(key);
        let mut connection = self.connection.clone();
        let value: Option<Vec<u8>> = redis::cmd("GET")
            .arg(key)
            .query_async(&mut connection)
            .await?;

        Ok(value)
    }

    async fn set(&self, key: &str, value: &[u8], ttl: Duration) -> Result<(), CacheError> {
        super::validate_key(key)?;
        super::validate_ttl(ttl)?;

        let key = self.key(key);
        let mut connection = self.connection.clone();
        let _: () = redis::cmd("SET")
            .arg(key)
            .arg(value)
            .arg("PX")
            .arg(ttl.as_millis().max(1) as u64)
            .query_async(&mut connection)
            .await?;

        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), CacheError> {
        RedisCache::delete(self, key).await
    }

    async fn ping(&self) -> Result<(), CacheError> {
        RedisCache::ping(self).await
    }
}
