//! The Sentry client. It sends one event for each panic, for each error that ends
//! a request with a 500 `internal_error`, and for each failed job, and nothing
//! while `SENTRY_DSN` is empty. See docs/ERROR_TRACKING.md.

use std::{collections::BTreeMap, fmt, time::Duration};

use axum::{extract::Request, middleware::Next, response::Response};
use opentelemetry::trace::TraceContextExt;
use sentry::{
    ClientInitGuard, ClientOptions, Hub, Level, SentryFutureExt,
    integrations::backtrace::{current_stacktrace, parse_stacktrace},
    protocol::{Context, Event, Exception, Mechanism, TraceContext},
    types::Dsn,
};
use serde_json::Value;
use thiserror::Error;
use tracing::Span;
use tracing_opentelemetry::OpenTelemetrySpanExt;

use super::{Failure, Reporter, current_job, current_request};
use crate::{
    config::Config,
    telemetry::{self, VERSION},
};

/// The event context that links an event to its trace.
const TRACE_CONTEXT: &str = "trace";

/// Deliberately without the value or the SDK's own error, which can quote it.
#[derive(Debug, Error)]
#[error("SENTRY_DSN is not a valid Sentry DSN")]
pub struct InvalidDsn;

/// Whether this process reports failures, and what to send when it stops.
#[must_use = "call `log_state` once logging works and `stop` on shutdown"]
pub struct ErrorTracking {
    guard: Option<ClientInitGuard>,
    shutdown_timeout: Duration,
}

impl fmt::Debug for ErrorTracking {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ErrorTracking")
            .field("enabled", &self.guard.is_some())
            .finish_non_exhaustive()
    }
}

impl ErrorTracking {
    /// Installs the Sentry client for this process, or nothing at all while
    /// `SENTRY_DSN` is empty.
    ///
    /// # Errors
    ///
    /// Returns an error when `SENTRY_DSN` is not a DSN.
    pub fn install(config: &Config) -> Result<Self, InvalidDsn> {
        let guard = if config.sentry_dsn.is_empty() {
            None
        } else {
            let guard = sentry::init(options(config)?);
            super::install(Sentry);
            Some(guard)
        };

        Ok(Self {
            guard,
            shutdown_timeout: Duration::from_secs(config.shutdown_timeout_seconds),
        })
    }

    /// Writes the one startup line that says whether failures are reported.
    pub fn log_state(&self) {
        if self.guard.is_some() {
            tracing::info!("error tracking enabled");
        } else {
            tracing::info!(reason = "SENTRY_DSN is empty", "error tracking disabled");
        }
    }

    /// Sends what is pending, waiting at most `SHUTDOWN_TIMEOUT_SECONDS`. It
    /// blocks, so call it after the server has stopped.
    pub fn stop(self) {
        if let Some(guard) = self.guard
            && !guard.close(Some(self.shutdown_timeout))
        {
            tracing::warn!("error reports were still pending at shutdown");
        }
    }
}

/// Gives every request its own Sentry hub, so what a handler adds with
/// `sentry::configure_scope` never ends up in the event of another request.
pub async fn isolate(request: Request, next: Next) -> Response {
    next.run(request)
        .bind_hub(Hub::new_from_top(Hub::main()))
        .await
}

fn options(config: &Config) -> Result<ClientOptions, InvalidDsn> {
    let dsn: Dsn = config.sentry_dsn.parse().map_err(|_| InvalidDsn)?;
    // Sentry's tracing stays off, its default: OpenTelemetry owns tracing, and
    // two tracers would disagree.
    let mut options = ClientOptions::new()
        .release(VERSION)
        .environment(config.app_env.clone())
        // security: no client address, cookies, headers, or bodies.
        .send_default_pii(false)
        .before_send(|event| Some(complete(event)));
    options.dsn = Some(dsn);

    Ok(options)
}

struct Sentry;

impl Reporter for Sentry {
    fn report(&self, failure: Failure<'_>) {
        Hub::current().capture_event(event(failure));
    }
}

fn event(failure: Failure<'_>) -> Event<'static> {
    let (level, exception) = match failure {
        Failure::Panic(message) => (
            Level::Fatal,
            Exception {
                ty: "panic".to_owned(),
                value: Some(message.to_owned()),
                stacktrace: current_stacktrace(),
                mechanism: Some(Mechanism {
                    ty: "panic".to_owned(),
                    handled: Some(false),
                    ..Mechanism::default()
                }),
                ..Exception::default()
            },
        ),
        Failure::Error { detail, stack } => (
            Level::Error,
            Exception {
                ty: "AppError".to_owned(),
                value: Some(detail.to_owned()),
                stacktrace: stack.and_then(|stack| parse_stacktrace(&stack.to_string())),
                ..Exception::default()
            },
        ),
        // It has no stack: an error does not record where it was created.
        Failure::Job(error) => (
            Level::Error,
            Exception {
                ty: "JobError".to_owned(),
                value: Some(error.to_owned()),
                ..Exception::default()
            },
        ),
    };

    Event {
        level,
        exception: vec![exception].into(),
        ..Event::default()
    }
}

/// The last step before an event is sent, also for one the application captured
/// itself. It names the request or job, links the trace, removes the HTTP request and
/// response, and applies the log baseline's redaction to everything that holds
/// keys. Exception messages are free text, like log messages: never put a secret
/// or personal data in one.
fn complete(mut event: Event<'static>) -> Event<'static> {
    event.request = None;
    event
        .contexts
        .retain(|_, context| !matches!(context, Context::Response(_)));

    if let Some(request) = current_request() {
        event.transaction = Some(match &request.route {
            Some(route) => format!("{} {route}", request.method),
            None => request.method.to_owned(),
        });
        event.tags.insert("request_id".to_owned(), request.id);
        event
            .tags
            .insert("http.request.method".to_owned(), request.method.to_owned());
        event
            .tags
            .extend(request.route.map(|route| ("http.route".to_owned(), route)));
    }

    if let Some(job) = current_job() {
        // The names of the span attributes of a job.
        event
            .tags
            .insert("app.job.type".to_owned(), job.kind.clone());
        event
            .tags
            .insert("app.job.attempt".to_owned(), job.attempt.to_string());
        event.transaction = Some(job.kind);
    }

    // The SDK makes up a trace ID when it has none. It would point nowhere.
    event.contexts.remove(TRACE_CONTEXT);
    let context = Span::current().context();
    let trace = context.span().span_context().clone();
    if trace.is_valid() {
        let trace = TraceContext {
            trace_id: trace.trace_id().to_bytes().into(),
            span_id: trace.span_id().to_bytes().into(),
            ..TraceContext::default()
        };
        event
            .contexts
            .insert(TRACE_CONTEXT.to_owned(), trace.into());
    }

    for context in event.contexts.values_mut() {
        if let Context::Other(values) = context {
            redact(values);
        }
    }
    redact(&mut event.extra);
    for breadcrumb in &mut event.breadcrumbs.values {
        redact(&mut breadcrumb.data);
    }

    let mut tags = std::mem::take(&mut event.tags)
        .into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    redact(&mut tags);
    event.tags = tags
        .into_iter()
        .filter_map(|(key, value)| Some((key, value.as_str()?.to_owned())))
        .collect();

    event
}

fn redact(values: &mut BTreeMap<String, Value>) {
    let mut object = Value::Object(std::mem::take(values).into_iter().collect());
    telemetry::redact(&mut object);
    if let Value::Object(redacted) = object {
        values.extend(redacted);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        backtrace::Backtrace,
        sync::{Arc, Mutex},
    };

    use axum::{Router, body::Body, http, middleware::from_fn, routing::get};
    use sentry::{Client, Envelope, Transport};
    use serde_json::json;
    use tower::ServiceExt;

    use super::*;
    use crate::{
        error_tracking::{JobInfo, RequestInfo, set_job, set_request},
        telemetry::recorder::Recorder,
    };

    const PLANTED: &str = "planted-credential-value";

    #[derive(Default)]
    struct Sent(Mutex<Vec<Envelope>>);

    impl Transport for Sent {
        fn send_envelope(&self, envelope: Envelope) {
            self.0.lock().expect("envelopes lock").push(envelope);
        }
    }

    impl Sent {
        fn events(&self) -> Vec<Event<'static>> {
            let envelopes = self.0.lock().expect("envelopes lock");
            envelopes
                .iter()
                .filter_map(Envelope::event)
                .cloned()
                .collect()
        }

        fn only_event(&self) -> Event<'static> {
            let mut events = self.events();
            assert_eq!(events.len(), 1, "want one event, got {events:?}");

            events.remove(0)
        }
    }

    fn client() -> (Arc<Client>, Arc<Sent>) {
        let config = Config {
            app_env: "staging".to_owned(),
            sentry_dsn: "https://key@sentry.example/1".to_owned(),
            ..Config::default()
        };
        let sent = Arc::new(Sent::default());
        let options = options(&config).expect("valid DSN").transport(sent.clone());

        (Arc::new(Client::from(options)), sent)
    }

    /// Runs `work` with a client that keeps its events, and returns them.
    fn capture(work: impl FnOnce()) -> Arc<Sent> {
        let (client, sent) = client();
        Hub::run(Arc::new(Hub::new(Some(client), Arc::default())), work);

        sent
    }

    #[test]
    fn nothing_is_installed_without_a_dsn() {
        let tracking = ErrorTracking::install(&Config::default()).expect("no DSN is valid");

        assert!(tracking.guard.is_none());
        tracking.stop();
    }

    #[test]
    fn an_invalid_dsn_is_named_but_not_quoted() {
        let config = Config {
            sentry_dsn: format!("https://{PLANTED}@"),
            ..Config::default()
        };
        let error = ErrorTracking::install(&config)
            .expect_err("invalid DSN")
            .to_string();

        assert!(error.contains("SENTRY_DSN"), "{error}");
        assert!(!error.contains(PLANTED), "{error}");
    }

    #[tokio::test]
    async fn a_panic_names_its_request_and_trace() {
        let recorder = Recorder::install();
        let sent = recorder
            .in_request(async {
                set_request(
                    &Span::current(),
                    RequestInfo {
                        id: "request-1".to_owned(),
                        method: "GET",
                        route: Some("/items/{id}".to_owned()),
                    },
                );
                capture(|| Sentry.report(Failure::Panic("no item")))
            })
            .await;

        let event = sent.only_event();
        assert_eq!(event.level, Level::Fatal);
        assert_eq!(event.release.as_deref(), Some(VERSION));
        assert_eq!(event.environment.as_deref(), Some("staging"));
        assert_eq!(event.transaction.as_deref(), Some("GET /items/{id}"));
        assert_eq!(event.tags["request_id"], "request-1");
        assert_eq!(event.tags["http.route"], "/items/{id}");

        let exception = &event.exception.values[0];
        assert_eq!(exception.value.as_deref(), Some("no item"));
        assert!(exception.stacktrace.is_some());

        let Some(Context::Trace(trace)) = event.contexts.get(TRACE_CONTEXT) else {
            panic!("no trace in {:?}", event.contexts);
        };
        let span = recorder.request_span();
        assert_eq!(
            trace.trace_id.to_string(),
            span.span_context.trace_id().to_string()
        );
    }

    #[tokio::test]
    async fn a_failed_job_names_its_type_attempt_and_trace() {
        let recorder = Recorder::install();
        let sent = recorder
            .in_request(async {
                set_job(
                    &Span::current(),
                    JobInfo {
                        kind: "invoice.send".to_owned(),
                        attempt: 2,
                    },
                );
                capture(|| Sentry.report(Failure::Job("queue: send: timed out")))
            })
            .await;

        let event = sent.only_event();
        assert_eq!(event.level, Level::Error);
        assert_eq!(event.transaction.as_deref(), Some("invoice.send"));
        assert_eq!(event.tags["app.job.type"], "invoice.send");
        assert_eq!(event.tags["app.job.attempt"], "2");
        assert!(!event.tags.contains_key("request_id"));
        assert_eq!(
            event.exception.values[0].value.as_deref(),
            Some("queue: send: timed out")
        );
        let Some(Context::Trace(trace)) = event.contexts.get(TRACE_CONTEXT) else {
            panic!("no trace in {:?}", event.contexts);
        };
        assert_eq!(
            trace.trace_id.to_string(),
            recorder.request_span().span_context.trace_id().to_string()
        );
    }

    #[test]
    fn an_error_has_the_stack_of_its_origin_and_no_made_up_trace() {
        #[inline(never)]
        fn load_order() -> Backtrace {
            Backtrace::force_capture()
        }

        let stack = load_order();
        let sent = capture(|| {
            Sentry.report(Failure::Error {
                detail: "could not load the order",
                stack: Some(&stack),
            });
        });

        let event = sent.only_event();
        assert_eq!(event.level, Level::Error);
        assert!(!event.contexts.contains_key(TRACE_CONTEXT));

        let exception = &event.exception.values[0];
        assert_eq!(exception.value.as_deref(), Some("could not load the order"));
        let stacktrace = exception.stacktrace.as_ref().expect("a stack");
        let is_origin = |name: &String| name.contains("load_order");
        assert!(
            stacktrace
                .frames
                .iter()
                .any(|frame| frame.function.as_ref().is_some_and(is_origin)),
            "{stacktrace:?}"
        );
    }

    #[test]
    fn everything_with_keys_is_redacted() {
        let sent = capture(|| {
            sentry::configure_scope(|scope| {
                let order = json!({"Profile": {"PassWord": PLANTED}, "Cookie": PLANTED, "id": 7});
                let order = serde_json::from_value(order).expect("an object");
                scope.set_context("order", Context::Other(order));
                scope.set_extra("api-key", PLANTED.into());
                scope.set_tag("user.token", PLANTED);
                scope.set_tag("plan", "free");
            });
            sentry::add_breadcrumb(sentry::Breadcrumb {
                data: [("OTP".to_owned(), PLANTED.into())].into(),
                ..sentry::Breadcrumb::default()
            });
            sentry::capture_event(Event {
                request: Some(sentry::protocol::Request {
                    query_string: Some(PLANTED.to_owned()),
                    ..sentry::protocol::Request::default()
                }),
                ..Event::default()
            });
        });

        let event = sent.only_event();
        let text = serde_json::to_string(&event).expect("serialize event");
        assert!(!text.contains(PLANTED), "{text}");
        assert_eq!(event.tags["plan"], "free");
        assert_eq!(event.tags["user.token"], telemetry::CENSORED);
        let Context::Other(order) = &event.contexts["order"] else {
            panic!("no order in {:?}", event.contexts);
        };
        assert_eq!(order["id"], 7);
        assert_eq!(order["Profile"]["PassWord"], telemetry::CENSORED);
        assert!(!order.contains_key("Cookie"));
    }

    #[tokio::test]
    async fn requests_do_not_share_a_scope() {
        let (client, sent) = client();
        Hub::main().bind_client(Some(client));
        let app = Router::new()
            .route(
                "/first",
                get(|| async { sentry::configure_scope(|scope| scope.set_tag("order", 7)) }),
            )
            .route(
                "/second",
                get(|| async { Sentry.report(Failure::Panic("no order")) }),
            )
            .layer(from_fn(isolate));

        for path in ["/first", "/second"] {
            let request = http::Request::get(path)
                .body(Body::empty())
                .expect("request");
            app.clone().oneshot(request).await.expect("response");
        }
        Hub::main().bind_client(None);

        assert!(!sent.only_event().tags.contains_key("order"));
    }
}
