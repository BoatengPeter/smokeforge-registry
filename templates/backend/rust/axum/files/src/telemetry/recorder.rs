//! Keeps the spans of one test in memory, for the unit tests of every module.

use opentelemetry::{
    global,
    trace::{SpanKind, TracerProvider},
};
use opentelemetry_sdk::{
    propagation::TraceContextPropagator,
    trace::{InMemorySpanExporter, SdkTracerProvider, SpanData},
};
use tracing::{Instrument, subscriber::DefaultGuard};
use tracing_subscriber::{Layer, filter::LevelFilter, layer::SubscriberExt};

use super::JsonLines;
use crate::config::Config;

/// Records the spans this thread finishes until it is dropped. Use it in a
/// `#[tokio::test]`, which runs every task on the test's own thread.
pub(crate) struct Recorder {
    spans: InMemorySpanExporter,
    _provider: SdkTracerProvider,
    _default: DefaultGuard,
}

impl Recorder {
    pub(crate) fn install() -> Self {
        global::set_text_map_propagator(TraceContextPropagator::new());
        let spans = InMemorySpanExporter::default();
        let provider = SdkTracerProvider::builder()
            .with_simple_exporter(spans.clone())
            .build();
        // The same two layers as in `init`: their filters affect each other.
        let lines = JsonLines::new(&Config::default(), std::io::sink);
        let subscriber = tracing_subscriber::registry()
            .with(lines.with_filter(LevelFilter::INFO))
            .with(super::spans(provider.tracer("test")));

        Self {
            spans,
            _provider: provider,
            _default: tracing::subscriber::set_default(subscriber),
        }
    }

    /// Runs `work` as part of a traced request.
    pub(crate) async fn in_request<T>(&self, work: impl Future<Output = T>) -> T {
        work.instrument(tracing::info_span!("request", otel.kind = "server"))
            .await
    }

    pub(crate) fn finished(&self) -> Vec<SpanData> {
        self.spans.get_finished_spans().expect("finished spans")
    }

    pub(crate) fn request_span(&self) -> SpanData {
        self.finished()
            .into_iter()
            .rfind(|span| span.span_kind == SpanKind::Server)
            .expect("request span")
    }

    pub(crate) fn client_spans(&self) -> Vec<SpanData> {
        let mut spans = self.finished();
        spans.retain(|span| span.span_kind == SpanKind::Client);

        spans
    }

    pub(crate) fn only_client_span(&self) -> SpanData {
        let mut spans = self.client_spans();
        assert_eq!(spans.len(), 1, "want one client span, got {spans:?}");

        spans.remove(0)
    }
}

/// The value of an attribute as text.
pub(crate) fn attribute(span: &SpanData, key: &str) -> Option<String> {
    span.attributes
        .iter()
        .find(|attribute| attribute.key.as_str() == key)
        .map(|attribute| attribute.value.to_string())
}
