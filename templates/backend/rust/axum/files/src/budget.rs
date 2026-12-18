//! Time and size budgets applied to every route.

use std::{sync::Arc, time::Duration};

use axum::{
    extract::{DefaultBodyLimit, MatchedPath, Request, State},
    http::header,
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{
    config::{Config, list},
    error::AppError,
};

/// Budgets per class of route. Routes are matched by pattern
/// (`/reports/{id}`), never by raw path.
#[derive(Clone, Debug)]
pub struct Budgets {
    request: Duration,
    long_request: Duration,
    long_routes: Vec<String>,
    streaming_routes: Vec<String>,
    body: usize,
    upload: usize,
    upload_routes: Vec<String>,
}

impl Budgets {
    /// Reads the budgets from validated configuration.
    #[must_use]
    pub fn new(config: &Config) -> Arc<Self> {
        Arc::new(Self {
            request: Duration::from_secs(config.request_timeout_seconds),
            long_request: Duration::from_secs(config.long_request_timeout_seconds),
            long_routes: list(&config.long_request_routes),
            streaming_routes: list(&config.streaming_routes),
            body: config.max_body_bytes,
            upload: config.max_upload_bytes,
            upload_routes: list(&config.upload_routes),
        })
    }
}

/// Returns the route pattern of a request, or an empty string when none matched.
pub(crate) fn route(request: &Request) -> String {
    request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_default()
}

/// Answers 504 when the time budget runs out. Dropping the handler cancels its
/// queries and outbound calls. Streaming routes have no deadline; they own
/// their heartbeat and idle timeout.
pub async fn deadline(
    State(budgets): State<Arc<Budgets>>,
    request: Request,
    next: Next,
) -> Response {
    let route = route(&request);
    if budgets.streaming_routes.contains(&route) {
        return next.run(request).await;
    }

    let budget = if budgets.long_routes.contains(&route) {
        budgets.long_request
    } else {
        budgets.request
    };
    let method = request.method().clone();
    let request_id = request
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();

    match tokio::time::timeout(budget, next.run(request)).await {
        Ok(response) => response,
        Err(_) => {
            tracing::warn!(route, %method, ?budget, request_id, "request exceeded its time budget");

            AppError::request_timeout().into_response()
        }
    }
}

/// Refuses a declared oversized body before the handler runs and caps how much
/// of a chunked one an extractor may read.
pub async fn body_limit(
    State(budgets): State<Arc<Budgets>>,
    mut request: Request,
    next: Next,
) -> Response {
    let limit = if budgets.upload_routes.contains(&route(&request)) {
        budgets.upload
    } else {
        budgets.body
    };
    let declared = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());

    if declared.is_some_and(|length| length > limit as u64) {
        return AppError::request_too_large().into_response();
    }

    DefaultBodyLimit::max(limit).apply(&mut request);
    request.extensions_mut().insert(BodyCap(limit));

    next.run(request).await
}

/// The body cap of the current route, for middleware that reads the body.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BodyCap(pub(crate) usize);
