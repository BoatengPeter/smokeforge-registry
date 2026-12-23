//! Durable job queue used by worker and scheduler binaries.

pub mod codec;
pub mod rabbitmq;
pub mod schedule;
// smokeforge:anchor queue-modules

use std::{error::Error, panic::AssertUnwindSafe};

use async_trait::async_trait;
use futures_util::FutureExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::Span;
use uuid::Uuid;

use crate::error_tracking::{self, Failure, JobInfo};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: Uuid,
    pub kind: String,
    pub payload: Value,
    pub attempt: u32,
    pub created_at: u64,
}

impl Job {
    pub fn new(kind: impl Into<String>, payload: Value) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: kind.into(),
            payload,
            attempt: 0,
            created_at: unix_time(),
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, QueueError> {
        serde_json::to_vec(self).map_err(|error| QueueError::Codec(error.to_string()))
    }

    pub fn decode(data: &[u8]) -> Result<Self, QueueError> {
        serde_json::from_slice(data).map_err(|error| QueueError::Codec(error.to_string()))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum QueueError {
    #[error("queue: {0}")]
    Message(String),
    #[error("queue codec: {0}")]
    Codec(String),
    /// Another error stopped the work. Use it, through [`QueueError::caused`],
    /// for every error that has a cause: only the cause itself, not its text, can
    /// tell a timeout from another failure in the job's `error.type`.
    #[error("queue: {context}: {source}")]
    Caused {
        context: &'static str,
        source: Box<dyn Error + Send + Sync>,
    },
}

impl QueueError {
    /// Wraps `source` with what was being done, such as `"send invoice"`.
    pub fn caused(context: &'static str, source: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self::Caused {
            context,
            source: source.into(),
        }
    }
}

/// Checks and records successfully processed jobs.
#[async_trait]
pub trait Deduplicator: Send + Sync {
    /// Returns true when the job was already processed successfully.
    async fn seen(&self, job: &Job) -> Result<bool, QueueError>;

    /// Records a successfully processed job until the marker expires.
    async fn mark(&self, job: &Job) -> Result<(), QueueError>;
}

#[async_trait]
pub trait Handler: Send + Sync {
    async fn handle(&self, job: Job) -> Result<(), QueueError>;
}

#[derive(Default)]
pub struct Registry {
    handlers: std::collections::HashMap<String, std::sync::Arc<dyn Handler>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, kind: impl Into<String>, handler: std::sync::Arc<dyn Handler>) {
        self.handlers.insert(kind.into(), handler);
    }

    pub fn lookup(&self, kind: &str) -> Option<std::sync::Arc<dyn Handler>> {
        self.handlers.get(kind).cloned()
    }
}

/// Runs one attempt of a job in the current span and reports a failure to error
/// tracking once. A panic fails the job like an error does, so it is retried and
/// dead-lettered instead of stopping the worker and every job in it.
///
/// # Errors
///
/// Returns the error of the handler, or one that stands for its panic.
pub async fn run_job(handler: &dyn Handler, job: Job) -> Result<(), QueueError> {
    error_tracking::set_job(
        &Span::current(),
        JobInfo {
            kind: job.kind.clone(),
            attempt: job.attempt,
        },
    );

    let work = AssertUnwindSafe(async { handler.handle(job).await });
    match work.catch_unwind().await {
        Ok(result) => {
            if let Err(error) = &result {
                error_tracking::report(Failure::Job(&error.to_string()));
            }

            result
        }
        // The panic hook has already logged and reported it.
        Err(_) => Err(QueueError::Message("the job handler panicked".to_owned())),
    }
}

/// Completes when the process is asked to stop, by Ctrl+C or SIGTERM. The worker
/// and the scheduler wait for it.
pub async fn shutdown_signal() {
    let interrupt = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::warn!(%error, "cannot listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::warn!(%error, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = interrupt => {},
        () = terminate => {},
    }
}

fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::{io, time::Duration};

    use super::*;
    use crate::telemetry::error_type;

    #[tokio::test]
    async fn a_cause_that_timed_out_is_found_behind_a_queue_error() {
        let elapsed = tokio::time::timeout(Duration::ZERO, std::future::pending::<()>())
            .await
            .expect_err("nothing completes");
        let error = QueueError::caused("send invoice", elapsed);

        assert_eq!(error_type(&error), "timeout");
        assert!(error.to_string().starts_with("queue: send invoice: "));

        let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
        assert_eq!(
            error_type(&QueueError::caused("send invoice", refused)),
            "_OTHER"
        );
    }
}
