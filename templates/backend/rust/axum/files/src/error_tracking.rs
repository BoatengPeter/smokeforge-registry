//! Where the application hands over the failures nobody handled: panics, and
//! errors that end a request with a 500 `internal_error`. The base only calls
//! [`report`]; the `error-tracking` feature adds the client that sends them.
//! Without the feature every call is a no-op.

use std::{backtrace::Backtrace, sync::OnceLock};

use tracing::Span;
use tracing_subscriber::{Registry, registry::LookupSpan};

// smokeforge:anchor error-tracking-modules

/// A failure nobody handled.
#[derive(Clone, Copy, Debug)]
pub enum Failure<'a> {
    /// The message of a panic, reported from the panic hook, so the current
    /// stack is the stack of the panic.
    Panic(&'a str),
    /// An unexpected error, with the stack of the place that created it.
    Error {
        detail: &'a str,
        stack: Option<&'a Backtrace>,
    },
}

/// Sends failures somewhere. It must return quickly: it runs inside the request.
pub trait Reporter: Send + Sync {
    fn report(&self, failure: Failure<'_>);
}

static REPORTER: OnceLock<Box<dyn Reporter>> = OnceLock::new();

/// Sends every later failure of this process to `reporter`. Only the first call
/// has an effect.
pub fn install(reporter: impl Reporter + 'static) {
    let _ = REPORTER.set(Box::new(reporter));
}

/// Hands `failure` to the installed reporter, if there is one.
pub fn report(failure: Failure<'_>) {
    if let Some(reporter) = REPORTER.get() {
        reporter.report(failure);
    }
}

/// The stack of the place that created an error. It is captured only when
/// something will report it, and symbols are looked up only then.
#[derive(Debug, Default)]
pub struct Stack(Option<Box<Backtrace>>);

impl Stack {
    pub(crate) fn capture() -> Self {
        Self(REPORTER.get().map(|_| Box::new(Backtrace::force_capture())))
    }

    pub(crate) fn get(&self) -> Option<&Backtrace> {
        self.0.as_deref()
    }
}

/// The HTTP request a failure belongs to. It holds nothing a caller controls
/// beyond the validated request ID: no path, query, header, or body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestInfo {
    pub id: String,
    pub method: &'static str,
    /// The route pattern, or `None` when no route matched.
    pub route: Option<String>,
}

/// Remembers `request` on its span.
pub(crate) fn set_request(span: &Span, request: RequestInfo) {
    span.with_subscriber(|(id, subscriber)| {
        if let Some(span) = subscriber
            .downcast_ref::<Registry>()
            .and_then(|registry| registry.span(id))
        {
            span.extensions_mut().replace(request);
        }
    });
}

/// The request the current span belongs to, at any depth.
#[must_use]
pub fn current_request() -> Option<RequestInfo> {
    Span::current()
        .with_subscriber(|(id, subscriber)| {
            let span = subscriber.downcast_ref::<Registry>()?.span(id)?;

            span.scope()
                .find_map(|span| span.extensions().get::<RequestInfo>().cloned())
        })
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_span_belongs_to_its_request() {
        let _default = tracing::subscriber::set_default(tracing_subscriber::registry());
        let request = RequestInfo {
            id: "request-1".to_owned(),
            method: "GET",
            route: Some("/items/{id}".to_owned()),
        };
        let span = tracing::error_span!("request");
        set_request(&span, request.clone());

        assert_eq!(current_request(), None);
        let nested = span.in_scope(|| tracing::info_span!("query"));
        assert_eq!(nested.in_scope(current_request), Some(request));
    }

    #[test]
    fn stacks_cost_nothing_without_a_reporter() {
        assert!(Stack::capture().get().is_none());
    }
}
