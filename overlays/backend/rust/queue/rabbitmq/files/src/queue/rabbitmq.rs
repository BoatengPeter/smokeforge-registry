mod telemetry;

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::StreamExt;
use lapin::{
    BasicProperties, Connection, ConnectionProperties,
    message::Delivery,
    options::{
        BasicAckOptions, BasicConsumeOptions, BasicNackOptions, BasicPublishOptions,
        BasicQosOptions, QueueDeclareOptions,
    },
    types::{AMQPValue, FieldTable},
    uri::AMQPUri,
};
use opentelemetry::KeyValue;
use tracing::Instrument;

use self::telemetry::Messaging;
use crate::{
    config::Config,
    error::AppError,
    queue::{
        Deduplicator, Handler, Job, QueueError, Registry,
        codec::{Codec, JsonCodec},
        run_job,
    },
    telemetry::{TracedCall, error_type, log_trace_ids},
};

/// How to settle a delivery. Each failure carries the `error.type` of its span.
enum Processing {
    Complete,
    Requeue(&'static str),
    Retry(Job, &'static str),
    Failed(QueueError, &'static str),
}

const RETRY_DELAYS_MILLIS: [u64; 3] = [1_000, 5_000, 30_000];

pub struct Rabbit {
    channel: lapin::Channel,
    queue: String,
    dlq: String,
    retry_queues: Vec<(String, u64)>,
    max_retries: u32,
    codec: Arc<dyn Codec>,
    deduplicator: Option<Arc<dyn Deduplicator>>,
    messaging: Messaging,
}

impl Rabbit {
    pub async fn connect(config: &Config) -> Result<Self, AppError> {
        let connection = Connection::connect_uri(
            server_uri(&config.rabbitmq_url)?,
            ConnectionProperties::default(),
        )
        .await
        .map_err(|_| AppError::internal("could not connect to RabbitMQ"))?;
        let channel = connection
            .create_channel()
            .await
            .map_err(|_| AppError::internal("could not open RabbitMQ channel"))?;

        for queue in [&config.rabbitmq_queue, &config.rabbitmq_dlq] {
            channel
                .queue_declare(
                    queue.as_str().into(),
                    QueueDeclareOptions {
                        durable: true,
                        ..QueueDeclareOptions::default()
                    },
                    FieldTable::default(),
                )
                .await
                .map_err(|_| AppError::internal("could not declare RabbitMQ queue"))?;
        }

        let retry_queues = RETRY_DELAYS_MILLIS
            .iter()
            .enumerate()
            .map(|(index, ttl)| {
                (
                    format!("{}.retry.{}", config.rabbitmq_queue, index + 1),
                    *ttl,
                )
            })
            .collect::<Vec<_>>();

        for (queue, ttl) in &retry_queues {
            let mut arguments = FieldTable::default();
            arguments.insert(
                "x-message-ttl".into(),
                AMQPValue::LongUInt(u32::try_from(*ttl).unwrap_or(u32::MAX)),
            );
            arguments.insert(
                "x-dead-letter-exchange".into(),
                AMQPValue::LongString("".into()),
            );
            arguments.insert(
                "x-dead-letter-routing-key".into(),
                AMQPValue::LongString(config.rabbitmq_queue.clone().into()),
            );

            channel
                .queue_declare(
                    queue.as_str().into(),
                    QueueDeclareOptions {
                        durable: true,
                        ..QueueDeclareOptions::default()
                    },
                    arguments,
                )
                .await
                .map_err(|_| AppError::internal("could not declare RabbitMQ retry queue"))?;
        }

        Ok(Self {
            channel,
            queue: config.rabbitmq_queue.clone(),
            dlq: config.rabbitmq_dlq.clone(),
            retry_queues,
            max_retries: config.rabbitmq_max_retries,
            codec: Arc::new(JsonCodec),
            deduplicator: None,
            messaging: Messaging::new(&config.rabbitmq_url),
        })
    }

    pub fn with_codec(mut self, codec: Arc<dyn Codec>) -> Self {
        self.codec = codec;
        self
    }

    pub fn with_deduplicator(mut self, deduplicator: Arc<dyn Deduplicator>) -> Self {
        self.deduplicator = Some(deduplicator);
        self
    }

    pub async fn publish(&self, job: &Job) -> Result<(), QueueError> {
        let body = self.codec.encode(job)?;

        self.send(&self.queue, &body, Some(job)).await
    }

    /// Publishes to a queue through the default exchange, in a producer span
    /// whose trace context travels in the headers.
    async fn send(&self, queue: &str, body: &[u8], job: Option<&Job>) -> Result<(), QueueError> {
        let (call, headers) = self.messaging.publish(queue, job);
        let mut properties = BasicProperties::default()
            .with_delivery_mode(2)
            .with_headers(headers);
        if let Some(job) = job {
            properties = properties.with_message_id(job.id.to_string().into());
        }

        let publish = async {
            self.channel
                .basic_publish(
                    "".into(),
                    queue.into(),
                    BasicPublishOptions::default(),
                    body,
                    properties,
                )
                .await?
                .await
        };
        call.run(publish, |error| error_type(error))
            .await
            .map_err(|error| QueueError::caused("publish", error))?;

        Ok(())
    }

    /// Processes jobs one after another until `shutdown` completes. A job that
    /// has started is finished first; prefetched ones go back to the queue.
    pub async fn run(
        &self,
        registry: Arc<Registry>,
        prefetch: u16,
        shutdown: impl Future<Output = ()>,
    ) -> Result<(), AppError> {
        self.channel
            .basic_qos(prefetch, BasicQosOptions::default())
            .await
            .map_err(|_| AppError::internal("could not set RabbitMQ prefetch"))?;

        let mut consumer = self
            .channel
            .basic_consume(
                self.queue.as_str().into(),
                "smokeforge-worker".into(),
                BasicConsumeOptions::default(),
                FieldTable::default(),
            )
            .await
            .map_err(|_| AppError::internal("could not consume RabbitMQ queue"))?;

        tokio::pin!(shutdown);
        loop {
            let delivery = tokio::select! {
                biased;
                () = &mut shutdown => return Ok(()),
                delivery = consumer.next() => delivery,
            };
            let Some(delivery) = delivery else {
                return Ok(());
            };
            let delivery = delivery.map_err(|_| AppError::internal("RabbitMQ delivery failed"))?;

            self.handle(&registry, &delivery).await;
        }
    }

    /// Processes and settles one delivery in a consumer span. Retries and dead
    /// letters are published inside it, so the next attempt links back to it.
    async fn handle(&self, registry: &Registry, delivery: &Delivery) {
        let call = self.messaging.process(&self.queue, delivery);
        log_trace_ids(call.span());

        let work = async {
            let outcome = match self.codec.decode(&delivery.data) {
                Ok(job) => self.process(registry, job, &call).await,
                Err(error) => Processing::Failed(error, "invalid_message"),
            };

            self.settle(delivery, outcome).await
        };

        match work.instrument(call.span().clone()).await {
            None => call.succeed(),
            Some(error_type) => call.fail(error_type),
        }
    }

    /// Settles a delivery and returns the `error.type` of a job that failed.
    async fn settle(&self, delivery: &Delivery, outcome: Processing) -> Option<&'static str> {
        match outcome {
            Processing::Complete => {
                let _ = delivery.ack(BasicAckOptions::default()).await;

                None
            }
            Processing::Requeue(error_type) => {
                nack(delivery, true).await;

                Some(error_type)
            }
            Processing::Retry(job, error_type) => {
                match self.publish_retry(&job).await {
                    Ok(()) => {
                        let _ = delivery.ack(BasicAckOptions::default()).await;
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "job retry publish failed; requeueing");
                        nack(delivery, true).await;
                    }
                }

                Some(error_type)
            }
            Processing::Failed(error, error_type) => {
                tracing::warn!(error = %error, "job failed; dead-lettering");
                nack(delivery, false).await;
                let job = self.codec.decode(&delivery.data).ok();
                let _ = self.send(&self.dlq, &delivery.data, job.as_ref()).await;

                Some(error_type)
            }
        }
    }

    async fn process(&self, registry: &Registry, job: Job, call: &TracedCall) -> Processing {
        call.set_attribute(KeyValue::new("app.job.type", job.kind.clone()));
        call.set_attribute(KeyValue::new("app.job.attempt", i64::from(job.attempt)));

        let Some(handler) = registry.lookup(&job.kind) else {
            return Processing::Failed(
                QueueError::Message("unknown job type".to_owned()),
                "unknown_job_type",
            );
        };

        if let Some(deduplicator) = &self.deduplicator {
            match deduplicator.seen(&job).await {
                Ok(true) => {
                    tracing::debug!(job_id = %job.id, "duplicate job acknowledged");

                    return Processing::Complete;
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(
                        job_id = %job.id,
                        error = %error,
                        "dedupe check failed; requeueing"
                    );

                    return Processing::Requeue(error_type(&error));
                }
            }
        }

        let marker_job = job.clone();

        match run_job(handler.as_ref(), job.clone()).await {
            Ok(()) => {
                if let Some(deduplicator) = &self.deduplicator
                    && let Err(error) = deduplicator.mark(&marker_job).await
                {
                    tracing::warn!(
                        job_id = %marker_job.id,
                        error = %error,
                        "dedupe mark failed"
                    );
                }

                Processing::Complete
            }
            Err(error) if job.attempt < self.max_retries => {
                tracing::warn!(
                    job_id = %job.id,
                    attempt = job.attempt + 1,
                    error = %error,
                    "job failed; scheduling retry"
                );
                Processing::Retry(job, error_type(&error))
            }
            Err(error) => {
                let error_type = error_type(&error);

                Processing::Failed(error, error_type)
            }
        }
    }

    async fn publish_retry(&self, job: &Job) -> Result<(), QueueError> {
        let attempt = job.attempt.saturating_add(1);
        let index = usize::try_from(attempt.saturating_sub(1))
            .unwrap_or(usize::MAX)
            .min(self.retry_queues.len().saturating_sub(1));
        let queue = &self.retry_queues[index].0;

        let mut retry = job.clone();
        retry.attempt = attempt;

        let body = self.codec.encode(&retry)?;

        self.send(queue, &body, Some(&retry)).await
    }
}

/// Parses `RABBITMQ_URL`. A bare `/` after the host is the default vhost, as in
/// other AMQP clients; lapin reads it as a vhost with an empty name.
fn server_uri(url: &str) -> Result<AMQPUri, AppError> {
    let mut uri: AMQPUri = url
        .parse()
        .map_err(|_| AppError::internal("RABBITMQ_URL is invalid"))?;
    if uri.vhost.is_empty() {
        "/".clone_into(&mut uri.vhost);
    }

    Ok(uri)
}

async fn nack(delivery: &Delivery, requeue: bool) {
    let _ = delivery
        .nack(BasicNackOptions {
            requeue,
            multiple: false,
        })
        .await;
}

pub struct HeartbeatHandler;

#[async_trait]
impl Handler for HeartbeatHandler {
    async fn handle(&self, job: Job) -> Result<(), QueueError> {
        tracing::info!(job_id = %job.id, "queue heartbeat received");

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_slash_is_the_default_vhost() {
        for (url, vhost) in [
            ("amqp://user:pass@localhost:5672/", "/"),
            ("amqp://user:pass@localhost:5672", "/"),
            ("amqp://user:pass@localhost:5672/%2f", "/"),
            ("amqps://user:pass@localhost/orders", "orders"),
        ] {
            assert_eq!(server_uri(url).expect("URL").vhost, vhost, "{url}");
        }
    }

    #[test]
    fn an_invalid_url_is_refused_without_repeating_it() {
        let error = server_uri("http://user:planted@localhost").expect_err("not AMQP");

        assert!(!format!("{error:?}").contains("planted"));
    }
}
