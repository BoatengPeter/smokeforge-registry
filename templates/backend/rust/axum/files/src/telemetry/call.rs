//! Spans of calls to dependencies, through the OpenTelemetry API only. Every
//! feature that talks to a dependency uses them, so the spans stay uniform.

use std::{borrow::Cow, error::Error, io, iter, sync::Arc};

use opentelemetry::{
    Context, KeyValue,
    trace::{Status, TraceContextExt},
};
use reqwest::{RequestBuilder, Response, Url};
use tracing::{Instrument, Span};
use tracing_opentelemetry::OpenTelemetrySpanExt;

/// The `error.type` of a call that was dropped before it finished, for example
/// because its request ran out of time.
const CANCELED: &str = "canceled";

/// The span of a call in flight. It must be told how the call ended: dropping
/// it earlier records the call as `canceled`.
#[derive(Debug)]
#[must_use = "a call that is dropped at once is recorded as canceled"]
pub struct TracedCall {
    span: Span,
    finished: bool,
}

impl TracedCall {
    /// Starts a client span for a call to a dependency. It is a child of the
    /// current span. Without one the call belongs to no request or job (a
    /// startup check, a health check, a lease renewal), and it gets no span:
    /// each would be a trace of its own.
    pub fn client(name: &str, attributes: impl IntoIterator<Item = KeyValue>) -> Self {
        if !Context::current().span().span_context().is_valid() {
            return Self::new(Span::none());
        }

        let call = Self::new(tracing::info_span!(
            "client",
            otel.name = name,
            otel.kind = "client"
        ));
        for attribute in attributes {
            call.set_attribute(attribute);
        }

        call
    }

    /// Follows the work of a span that is already open.
    pub fn new(span: Span) -> Self {
        Self {
            span,
            finished: false,
        }
    }

    /// The span, to run the call in with [`Instrument::instrument`].
    #[must_use]
    pub fn span(&self) -> &Span {
        &self.span
    }

    /// Adds an attribute to the exported span only, never to log lines.
    pub fn set_attribute(&self, KeyValue { key, value, .. }: KeyValue) {
        self.span.set_attribute(key, value);
    }

    /// Ends a call that worked.
    pub fn succeed(mut self) {
        self.finished = true;
    }

    /// Ends a call that failed with a low-cardinality `error.type`. The error
    /// message is left out on purpose: it can hold data, and log redaction does
    /// not apply to spans.
    pub fn fail(mut self, error_type: impl Into<Cow<'static, str>>) {
        self.finished = true;
        self.mark_failed(error_type.into());
    }

    /// Runs `call` in the span and ends it with the result. `error_type` names
    /// a failure, usually with [`error_type`].
    ///
    /// # Errors
    ///
    /// Returns the error of `call`.
    pub async fn run<T, E>(
        self,
        call: impl Future<Output = Result<T, E>>,
        error_type: impl FnOnce(&E) -> &'static str,
    ) -> Result<T, E> {
        let result = call.instrument(self.span.clone()).await;
        match &result {
            Ok(_) => self.succeed(),
            Err(error) => self.fail(error_type(error)),
        }

        result
    }

    fn mark_failed(&self, error_type: Cow<'static, str>) {
        self.span.set_attribute("error.type", error_type);
        self.span.set_status(Status::error(""));
    }
}

impl Drop for TracedCall {
    fn drop(&mut self) {
        if !self.finished {
            self.mark_failed(CANCELED.into());
        }
    }
}

/// The `error.type` of a failure that carries no code of its own: `timeout` or
/// `_OTHER`.
#[must_use]
pub fn error_type(error: &(dyn Error + 'static)) -> &'static str {
    let timed_out = iter::successors(Some(error), |&error| error.source()).any(|error| {
        let error = unshared(error);

        error.is::<tokio::time::error::Elapsed>()
            || error
                .downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout)
            || error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::TimedOut)
    });

    if timed_out { "timeout" } else { "_OTHER" }
}

/// The error inside an `Arc`. The Redis client returns its cause that way, and an
/// `Arc` never downcasts to the type of the error in it.
fn unshared<'a>(error: &'a (dyn Error + 'static)) -> &'a (dyn Error + 'static) {
    match error.downcast_ref::<Arc<dyn Error + Send + Sync>>() {
        Some(shared) => &**shared,
        None => error,
    }
}

/// `server.address` and `server.port` of a URL. The port is the scheme's
/// default when the URL names none.
#[must_use]
pub fn server_attributes(url: &Url) -> Vec<KeyValue> {
    let address = url.host_str().map(|host| {
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned()
    });

    address
        .map(|address| KeyValue::new("server.address", address))
        .into_iter()
        .chain(
            url.port_or_known_default()
                .map(|port| KeyValue::new("server.port", i64::from(port))),
        )
        .collect()
}

/// `url.full` as it may be recorded: without credentials, query, or fragment.
#[must_use]
pub fn recorded_url(url: &Url) -> String {
    let mut url = url.clone();
    // These fail only for a URL that cannot hold credentials.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);

    url.into()
}

/// Sends an outgoing HTTP request in a client span named after its method. The
/// span ends with the response headers. It never records the query, and the
/// other side is not sent a `traceparent`.
///
/// # Errors
///
/// Returns the error of [`RequestBuilder::send`]. A 4xx or 5xx answer is a
/// response, not an error, but it marks the span as failed.
pub async fn send(request: RequestBuilder) -> Result<Response, reqwest::Error> {
    let (client, request) = request.build_split();
    let request = request?;
    let method = request.method().as_str().to_owned();
    let mut attributes = server_attributes(request.url());
    attributes.push(KeyValue::new("http.request.method", method.clone()));
    attributes.push(KeyValue::new("url.full", recorded_url(request.url())));

    let call = TracedCall::client(&method, attributes);
    let result = client
        .execute(request)
        .instrument(call.span().clone())
        .await;

    match &result {
        Ok(response) => {
            let status = response.status();
            call.set_attribute(KeyValue::new(
                "http.response.status_code",
                i64::from(status.as_u16()),
            ));
            if status.is_client_error() || status.is_server_error() {
                call.fail(status.as_str().to_owned());
            } else {
                call.succeed();
            }
        }
        Err(error) => call.fail(error_type(error)),
    }

    result
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::{Router, http::StatusCode, routing::get};
    use opentelemetry::trace::SpanKind;
    use tokio::net::TcpListener;

    use super::*;
    use crate::telemetry::recorder::{Recorder, attribute};

    #[tokio::test]
    async fn a_client_span_is_a_child_of_the_request() {
        let recorder = Recorder::install();

        recorder
            .in_request(async {
                TracedCall::client("GET", [KeyValue::new("db.system.name", "redis")]).succeed();
            })
            .await;

        let span = recorder.only_client_span();
        let request = recorder.request_span();
        assert_eq!(span.name, "GET");
        assert_eq!(span.span_kind, SpanKind::Client);
        assert_eq!(span.status, Status::Unset);
        assert_eq!(span.parent_span_id, request.span_context.span_id());
        assert_eq!(attribute(&span, "db.system.name").as_deref(), Some("redis"));
    }

    #[tokio::test]
    async fn a_client_span_joins_the_request_from_a_span_that_is_not_exported() {
        let recorder = Recorder::install();

        recorder
            .in_request(
                async { TracedCall::client("GET", []).succeed() }
                    .instrument(tracing::debug_span!("detail")),
            )
            .await;

        assert_eq!(
            recorder.only_client_span().parent_span_id,
            recorder.request_span().span_context.span_id()
        );
    }

    #[tokio::test]
    async fn work_outside_a_request_has_no_client_span() {
        let recorder = Recorder::install();

        TracedCall::client("GET", []).succeed();
        async { TracedCall::client("GET", []).succeed() }
            .instrument(tracing::error_span!(target: crate::telemetry::UNTRACED, "request"))
            .await;

        assert!(recorder.finished().is_empty());
    }

    #[tokio::test]
    async fn a_failure_has_an_error_type_and_no_message() {
        let recorder = Recorder::install();

        let result = recorder
            .in_request(TracedCall::client("GET", []).run(
                async { Err::<(), _>(io::Error::other("key user:1 is bad")) },
                |error| error_type(error),
            ))
            .await;
        assert!(result.is_err());
        // Built outside the request, so it had no parent and no span.
        assert_eq!(recorder.finished().len(), 1);

        let result = recorder
            .in_request(async {
                TracedCall::client("GET", [])
                    .run(
                        async { Err::<(), _>(io::Error::other("key user:1 is bad")) },
                        |error| error_type(error),
                    )
                    .await
            })
            .await;
        assert!(result.is_err());

        let span = recorder.only_client_span();
        assert_eq!(span.status, Status::error(""));
        assert_eq!(attribute(&span, "error.type").as_deref(), Some("_OTHER"));
        assert!(!format!("{span:?}").contains("user:1"));
    }

    #[tokio::test]
    async fn a_dropped_call_is_canceled() {
        let recorder = Recorder::install();

        recorder
            .in_request(async {
                let call = TracedCall::client("GET", [])
                    .run(std::future::pending::<Result<(), io::Error>>(), |error| {
                        error_type(error)
                    });
                let _ = tokio::time::timeout(Duration::from_millis(1), call).await;
            })
            .await;

        let span = recorder.only_client_span();
        assert_eq!(attribute(&span, "error.type").as_deref(), Some("canceled"));
        assert_eq!(span.status, Status::error(""));
    }

    #[tokio::test]
    async fn timeouts_are_found_behind_other_errors() {
        #[derive(Debug, thiserror::Error)]
        #[error("wrapped")]
        struct Wrapped(#[source] io::Error);

        let elapsed = tokio::time::timeout(Duration::ZERO, std::future::pending::<()>())
            .await
            .expect_err("nothing completes");
        assert_eq!(error_type(&elapsed), "timeout");
        assert_eq!(
            error_type(&Wrapped(io::ErrorKind::TimedOut.into())),
            "timeout"
        );
        assert_eq!(
            error_type(&Wrapped(io::ErrorKind::ConnectionRefused.into())),
            "_OTHER"
        );

        let shared: Arc<dyn Error + Send + Sync> =
            Arc::new(Wrapped(io::ErrorKind::TimedOut.into()));
        assert_eq!(error_type(&shared), "timeout");
        let shared: Arc<dyn Error + Send + Sync> =
            Arc::new(io::Error::from(io::ErrorKind::TimedOut));
        assert_eq!(error_type(&shared), "timeout");
    }

    #[test]
    fn recorded_addresses_hold_no_secrets() {
        let url: Url = "https://user:secret@[::1]/token?access_token=secret#secret"
            .parse()
            .expect("URL");

        assert_eq!(recorded_url(&url), "https://[::1]/token");
        assert_eq!(
            server_attributes(&url),
            [
                KeyValue::new("server.address", "::1"),
                KeyValue::new("server.port", 443),
            ]
        );
    }

    #[tokio::test]
    async fn outgoing_requests_are_traced_without_their_query() {
        let recorder = Recorder::install();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let router = Router::new()
            .route(
                "/profile",
                // Answers 400 when it is sent trace context.
                get(|headers: axum::http::HeaderMap| async move {
                    if headers.contains_key("traceparent") {
                        StatusCode::BAD_REQUEST
                    } else {
                        StatusCode::OK
                    }
                }),
            )
            .route("/refused", get(|| async { StatusCode::FORBIDDEN }));
        tokio::spawn(async move { axum::serve(listener, router).await });
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("client");

        recorder
            .in_request(async {
                for path in ["profile", "refused"] {
                    let url = format!("http://{address}/{path}?access_token=planted");
                    send(client.get(url)).await.expect("response");
                }
            })
            .await;

        let spans = recorder.client_spans();
        let [profile, refused] = spans.as_slice() else {
            panic!("want two client spans, got {spans:?}");
        };
        assert_eq!(profile.name, "GET");
        assert_eq!(profile.status, Status::Unset);
        assert_eq!(
            attribute(profile, "url.full"),
            Some(format!("http://{address}/profile"))
        );
        assert_eq!(
            attribute(profile, "http.response.status_code").as_deref(),
            Some("200")
        );
        assert_eq!(
            attribute(profile, "server.port"),
            Some(address.port().to_string())
        );
        assert_eq!(refused.status, Status::error(""));
        assert_eq!(attribute(refused, "error.type").as_deref(), Some("403"));
        assert!(!format!("{spans:?}").contains("planted"));
    }
}
