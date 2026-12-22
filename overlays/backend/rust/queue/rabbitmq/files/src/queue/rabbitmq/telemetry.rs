//! Spans of published and processed jobs. Message bodies are never recorded.

use lapin::{
    message::Delivery,
    types::{AMQPValue, FieldTable},
    uri::AMQPUri,
};
use opentelemetry::{
    Context, KeyValue, global,
    propagation::{Extractor, Injector},
    trace::TraceContextExt,
};
use tracing::Span;
use tracing_opentelemetry::OpenTelemetrySpanExt;

use crate::{queue::Job, telemetry::TracedCall};

/// Starts the spans of one RabbitMQ server.
pub(super) struct Messaging {
    server: Vec<KeyValue>,
}

impl Messaging {
    pub(super) fn new(url: &str) -> Self {
        // Connecting reports an invalid URL; spans only lose the address.
        let server = url.parse::<AMQPUri>().map_or_else(
            |_| Vec::new(),
            |uri| {
                vec![
                    KeyValue::new("server.address", uri.authority.host),
                    KeyValue::new("server.port", i64::from(uri.authority.port)),
                ]
            },
        );

        Self { server }
    }

    /// Starts the producer span of a message to `queue` through the default
    /// exchange, and returns the headers that carry its W3C trace context.
    /// Outside a request or job the span starts a new trace, so the consumer
    /// always has something to link to. `job` is missing for a message that
    /// could not be decoded.
    pub(super) fn publish(&self, queue: &str, job: Option<&Job>) -> (TracedCall, FieldTable) {
        let destination = destination_name("", queue, "");
        let span = tracing::info_span!(
            "publish",
            otel.name = format!("publish {destination}"),
            otel.kind = "producer"
        );
        let message_id = job.map(|job| job.id.to_string());
        self.describe(
            &span,
            ("publish", "send"),
            destination,
            queue,
            message_id.as_deref(),
        );
        if let Some(job) = job {
            span.set_attribute("app.job.type", job.kind.clone());
        }

        let mut headers = FieldTable::default();
        global::get_text_map_propagator(|propagator| {
            propagator.inject_context(&span.context(), &mut HeaderInjector(&mut headers));
        });

        (TracedCall::new(span), headers)
    }

    /// Starts the consumer span of one delivery. It is the root of its own
    /// trace, linked to the publishing span: a job can run long after the
    /// request that queued it, and more than once.
    pub(super) fn process(&self, queue: &str, delivery: &Delivery) -> TracedCall {
        let routing_key = delivery.routing_key.as_str();
        let destination = destination_name(delivery.exchange.as_str(), routing_key, queue);
        let span = tracing::info_span!(
            parent: None,
            "process",
            otel.name = format!("process {destination}"),
            otel.kind = "consumer"
        );
        self.describe(
            &span,
            ("process", "process"),
            destination,
            routing_key,
            delivery
                .properties
                .message_id()
                .as_ref()
                .map(|id| id.as_str()),
        );
        span.set_attribute(
            "rabbitmq.message.delivery_tag",
            i64::try_from(delivery.delivery_tag).unwrap_or(i64::MAX),
        );

        if let Some(headers) = delivery.properties.headers() {
            let publisher = global::get_text_map_propagator(|propagator| {
                propagator.extract_with_context(&Context::new(), &HeaderExtractor(headers))
            });
            // An invalid span context is no link.
            span.add_link(publisher.span().span_context().clone());
        }

        TracedCall::new(span)
    }

    fn describe(
        &self,
        span: &Span,
        (operation, operation_type): (&'static str, &'static str),
        destination: String,
        routing_key: &str,
        message_id: Option<&str>,
    ) {
        for KeyValue { key, value, .. } in self.server.iter().cloned() {
            span.set_attribute(key, value);
        }
        span.set_attribute("messaging.system.name", "rabbitmq");
        span.set_attribute("messaging.operation.name", operation);
        span.set_attribute("messaging.operation.type", operation_type);
        span.set_attribute("messaging.destination.name", destination);
        if !routing_key.is_empty() {
            span.set_attribute("rabbitmq.destination.routing_key", routing_key.to_owned());
        }
        if let Some(message_id) = message_id {
            span.set_attribute("messaging.message.id", message_id.to_owned());
        }
    }
}

/// Joins the exchange, routing key, and queue with colons. It leaves out empty
/// parts (the default exchange) and a queue that is named like the routing key.
fn destination_name(exchange: &str, routing_key: &str, queue: &str) -> String {
    let queue = if queue == routing_key { "" } else { queue };
    let parts: Vec<_> = [exchange, routing_key, queue]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();

    parts.join(":")
}

struct HeaderInjector<'a>(&'a mut FieldTable);

impl Injector for HeaderInjector<'_> {
    fn set(&mut self, key: &str, value: String) {
        self.0
            .insert(key.into(), AMQPValue::LongString(value.into()));
    }
}

struct HeaderExtractor<'a>(&'a FieldTable);

impl Extractor for HeaderExtractor<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        match self.0.inner().get(key)? {
            AMQPValue::LongString(value) => std::str::from_utf8(value.as_bytes()).ok(),
            AMQPValue::ShortString(value) => Some(value.as_str()),
            _ => None,
        }
    }

    fn keys(&self) -> Vec<&str> {
        self.0.inner().keys().map(|key| key.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use lapin::BasicProperties;
    use opentelemetry::trace::{SpanId, SpanKind, Status};

    use super::*;
    use crate::telemetry::recorder::{Recorder, attribute};

    fn messaging() -> Messaging {
        Messaging::new("amqp://user:secret@mq.internal:5673/")
    }

    fn job() -> Job {
        Job::new("system.heartbeat", serde_json::json!({"note": "planted"}))
    }

    fn delivery(headers: FieldTable, job: &Job) -> Delivery {
        let mut delivery = Delivery::mock(
            7,
            "".into(),
            "jobs".into(),
            false,
            job.encode().expect("job"),
        );
        delivery.properties = BasicProperties::default()
            .with_headers(headers)
            .with_message_id(job.id.to_string().into());

        delivery
    }

    #[test]
    fn destinations_leave_out_empty_and_repeated_parts() {
        assert_eq!(destination_name("", "jobs", "jobs"), "jobs");
        assert_eq!(destination_name("events", "jobs", "jobs"), "events:jobs");
        assert_eq!(destination_name("events", "a", "jobs"), "events:a:jobs");
        assert_eq!(destination_name("events", "", ""), "events");
    }

    #[tokio::test]
    async fn a_job_links_back_to_the_request_that_published_it() {
        let recorder = Recorder::install();
        let job = job();

        let headers = recorder
            .in_request(async {
                let (call, headers) = messaging().publish("jobs", Some(&job));
                call.succeed();
                headers
            })
            .await;
        let call = messaging().process("jobs", &delivery(headers, &job));
        call.succeed();

        let spans = recorder.finished();
        let of = |kind| {
            spans
                .iter()
                .find(|span| span.span_kind == kind)
                .expect("span")
        };
        let (publish, process) = (of(SpanKind::Producer), of(SpanKind::Consumer));
        assert_eq!(publish.name, "publish jobs");
        assert_eq!(
            publish.parent_span_id,
            of(SpanKind::Server).span_context.span_id()
        );
        assert_eq!(process.name, "process jobs");
        assert_eq!(process.parent_span_id, SpanId::INVALID);
        assert_ne!(
            process.span_context.trace_id(),
            publish.span_context.trace_id()
        );
        assert_eq!(process.links.links.len(), 1);
        assert_eq!(
            process.links.links[0].span_context.span_id(),
            publish.span_context.span_id()
        );

        let id = job.id.to_string();
        for (span, operation, operation_type) in [
            (publish, "publish", "send"),
            (process, "process", "process"),
        ] {
            for (key, value) in [
                ("messaging.system.name", "rabbitmq"),
                ("messaging.operation.name", operation),
                ("messaging.operation.type", operation_type),
                ("messaging.destination.name", "jobs"),
                ("rabbitmq.destination.routing_key", "jobs"),
                ("messaging.message.id", id.as_str()),
                ("server.address", "mq.internal"),
                ("server.port", "5673"),
            ] {
                assert_eq!(attribute(span, key).as_deref(), Some(value), "{key}");
            }
        }
        assert_eq!(
            attribute(publish, "app.job.type").as_deref(),
            Some("system.heartbeat")
        );
        assert_eq!(
            attribute(process, "rabbitmq.message.delivery_tag").as_deref(),
            Some("7")
        );
        let exported = format!("{spans:?}");
        assert!(!exported.contains("planted") && !exported.contains("secret"));
    }

    #[tokio::test]
    async fn publishing_outside_a_request_starts_a_trace() {
        let recorder = Recorder::install();

        let (call, headers) = messaging().publish("jobs", Some(&job()));
        call.fail("timeout");

        let spans = recorder.finished();
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].parent_span_id, SpanId::INVALID);
        assert_eq!(spans[0].status, Status::error(""));
        assert!(headers.contains_key("traceparent"));
    }

    #[tokio::test]
    async fn a_job_without_trace_context_has_no_link() {
        let recorder = Recorder::install();

        messaging()
            .process("jobs", &delivery(FieldTable::default(), &job()))
            .succeed();

        assert!(recorder.finished()[0].links.links.is_empty());
    }
}
