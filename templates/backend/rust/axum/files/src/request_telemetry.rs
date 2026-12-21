//! The server span and metrics of each request, recorded through the
//! OpenTelemetry API. Without the `observability` feature the API is a no-op:
//! nothing is recorded, and an incoming `traceparent` is ignored.
//!
//! [`RequestSpan`] opens one span per request for `TraceLayer`. It is the same
//! span the log baseline uses, so every line written during the request
//! carries `request_id` and, while a trace is active, `trace_id` and
//! `span_id`. [`measure`] records `http.server.request.duration` and
//! `http.server.active_requests`.
//!
//! Attributes follow the OpenTelemetry semantic conventions. `http.route` is
//! the matched pattern, unknown methods become `_OTHER`, `url.path` is on spans
//! only, and query strings, headers, and bodies are never recorded. Probes are
//! neither traced nor measured.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    extract::{MatchedPath, Request, State},
    http::{Extensions, Method, StatusCode, Version},
    middleware::Next,
    response::Response,
};
use opentelemetry::{
    Context, KeyValue, global,
    metrics::UpDownCounter,
    trace::{Status, TraceContextExt},
};
use opentelemetry_http::HeaderExtractor;
use tower_http::trace::{MakeSpan, OnResponse};
use tracing::Span;
use tracing_opentelemetry::OpenTelemetrySpanExt;

use crate::{
    config::Config,
    metrics::Metrics,
    ratelimit::{Network, client_ip},
    request_id, telemetry,
};

/// Probe routes: not traced, not measured, and logged only when they fail.
pub(crate) const PROBES: [&str; 2] = ["/healthz", "/readyz"];

/// The server never terminates TLS itself; a proxy in front of it does.
const SCHEME: &str = "http";

/// Opens the request span for `TraceLayer`.
#[derive(Clone, Debug)]
pub struct RequestSpan {
    trusted_proxies: Arc<[Network]>,
}

impl RequestSpan {
    /// Reads the trusted proxies from `config`.
    ///
    /// # Errors
    ///
    /// Returns an error when `TRUSTED_PROXIES` holds an invalid entry.
    pub fn new(config: &Config) -> Result<Self, String> {
        Ok(Self {
            trusted_proxies: config.trusted_networks()?.into(),
        })
    }

    /// Describes the request on its span and continues an incoming trace.
    fn trace(&self, span: &Span, request: &Request, route: Option<&str>) {
        let parent = global::get_text_map_propagator(|propagator| {
            propagator.extract_with_context(&Context::new(), &HeaderExtractor(request.headers()))
        });
        // This fails only when no OpenTelemetry layer is installed, and then
        // there is no trace to continue.
        let _ = span.set_parent(parent);

        let method = method_name(request.method());
        span.set_attribute("http.request.method", method);
        span.set_attribute("url.scheme", SCHEME);
        span.set_attribute("url.path", request.uri().path().to_owned());
        span.set_attribute(
            "network.protocol.version",
            protocol_version(request.version()),
        );

        if method == OTHER_METHOD {
            span.set_attribute(
                "http.request.method_original",
                request.method().as_str().to_owned(),
            );
        }

        if let Some(route) = route {
            span.set_attribute("http.route", route.to_owned());
        }

        if let Some(client) = client_ip(request, &self.trusted_proxies) {
            span.set_attribute("client.address", client.to_string());
        }

        // Reading the context starts the exported span, so its IDs are final.
        let context = span.context();
        let trace = context.span().span_context().clone();
        if trace.is_valid() {
            telemetry::set_log_field(span, "trace_id", trace.trace_id().to_string());
            telemetry::set_log_field(span, "span_id", trace.span_id().to_string());
        }
    }
}

impl MakeSpan<Body> for RequestSpan {
    fn make_span(&mut self, request: &Request) -> Span {
        let route = matched_route(request.extensions());

        // ERROR keeps the span enabled at every LOG_LEVEL, so even warn and
        // error lines carry its fields. Span levels only filter spans.
        let span = if is_probe(route) {
            tracing::error_span!(target: telemetry::UNTRACED, "request")
        } else {
            let span = tracing::error_span!(
                "request",
                otel.name = span_name(request.method(), route),
                otel.kind = "server",
            );
            self.trace(&span, request, route);
            span
        };

        if let Some(id) = request
            .headers()
            .get(&request_id::HEADER)
            .and_then(|value| value.to_str().ok())
        {
            telemetry::set_log_field(&span, "request_id", id);
        }

        span
    }
}

/// Records the response status on the request span; a 5xx marks it failed.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecordStatus;

impl<B> OnResponse<B> for RecordStatus {
    fn on_response(self, response: &axum::http::Response<B>, _: Duration, span: &Span) {
        let status = response.status();
        span.set_attribute("http.response.status_code", i64::from(status.as_u16()));

        if status.is_server_error() {
            span.set_attribute("error.type", status.as_str().to_owned());
            span.set_status(Status::error(
                status.canonical_reason().unwrap_or("server error"),
            ));
        }
    }
}

/// Middleware that measures every request except probes.
pub async fn measure(State(metrics): State<Metrics>, request: Request, next: Next) -> Response {
    let route = matched_route(request.extensions()).map(ToOwned::to_owned);
    if is_probe(route.as_deref()) {
        return next.run(request).await;
    }

    let started = Instant::now();
    let version = protocol_version(request.version());
    let mut attributes = vec![
        KeyValue::new("http.request.method", method_name(request.method())),
        KeyValue::new("url.scheme", SCHEME),
    ];
    let _active = ActiveRequest::start(&metrics.active_requests, &attributes);

    let response = next.run(request).await;

    attributes.push(KeyValue::new("network.protocol.version", version));
    attributes.extend(route.map(|route| KeyValue::new("http.route", route)));
    attributes.extend(status_attributes(response.status()));
    metrics
        .request_duration
        .record(started.elapsed().as_secs_f64(), &attributes);

    response
}

/// Counts a request as active until it is dropped, so a client that
/// disconnects early is not counted forever.
struct ActiveRequest {
    counter: UpDownCounter<i64>,
    attributes: Vec<KeyValue>,
}

impl ActiveRequest {
    fn start(counter: &UpDownCounter<i64>, attributes: &[KeyValue]) -> Self {
        counter.add(1, attributes);

        Self {
            counter: counter.clone(),
            attributes: attributes.to_vec(),
        }
    }
}

impl Drop for ActiveRequest {
    fn drop(&mut self) {
        self.counter.add(-1, &self.attributes);
    }
}

fn status_attributes(status: StatusCode) -> impl Iterator<Item = KeyValue> {
    let error = status
        .is_server_error()
        .then(|| KeyValue::new("error.type", status.as_str().to_owned()));

    std::iter::once(KeyValue::new(
        "http.response.status_code",
        i64::from(status.as_u16()),
    ))
    .chain(error)
}

pub(crate) fn matched_route(extensions: &Extensions) -> Option<&str> {
    extensions.get::<MatchedPath>().map(MatchedPath::as_str)
}

pub(crate) fn is_probe(route: Option<&str>) -> bool {
    route.is_some_and(|route| PROBES.contains(&route))
}

/// Recorded for any method outside the known set, so a caller cannot grow the
/// number of metric series.
const OTHER_METHOD: &str = "_OTHER";

fn method_name(method: &Method) -> &'static str {
    match *method {
        Method::CONNECT => "CONNECT",
        Method::DELETE => "DELETE",
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::OPTIONS => "OPTIONS",
        Method::PATCH => "PATCH",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::TRACE => "TRACE",
        _ => OTHER_METHOD,
    }
}

/// `{method} {route}`, the method alone for an unmatched request, and `HTTP`
/// for an unknown method, as the semantic conventions name server spans.
fn span_name(method: &Method, route: Option<&str>) -> String {
    let method = match method_name(method) {
        OTHER_METHOD => "HTTP",
        known => known,
    };

    match route {
        Some(route) => format!("{method} {route}"),
        None => method.to_owned(),
    }
}

fn protocol_version(version: Version) -> &'static str {
    match version {
        Version::HTTP_09 => "0.9",
        Version::HTTP_10 => "1.0",
        Version::HTTP_2 => "2",
        Version::HTTP_3 => "3",
        _ => "1.1",
    }
}
