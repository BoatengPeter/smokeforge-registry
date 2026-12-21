//! Request IDs: a valid incoming `X-Request-ID` (at most 128 characters of
//! `A-Z`, `a-z`, `0-9`, `.`, `_`, `-`) is kept and anything else is replaced
//! by a UUIDv7. The ID is echoed in the response and recorded on the request
//! span, so every log line of the request carries it as `request_id`.

use axum::{
    extract::Request,
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use tower_http::trace::MakeSpan;
use tracing::Span;
use uuid::Uuid;

/// The request and response header that carries the ID.
pub const HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Longest incoming ID that is kept.
const MAX_LENGTH: usize = 128;

/// Reports whether an incoming ID may be kept as sent.
#[must_use]
pub fn is_valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_LENGTH
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Replaces a missing or invalid `X-Request-ID` before any other layer reads
/// it, and copies the final ID onto the response.
pub async fn assign(mut request: Request, next: Next) -> Response {
    // security: only validated IDs reach logs and headers, so a caller cannot
    // inject line breaks or markup through this header.
    let id = request
        .headers()
        .get(&HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|value| is_valid(value))
        .map_or_else(|| Uuid::now_v7().to_string(), ToOwned::to_owned);
    // Kept IDs and UUIDs are visible ASCII, so this conversion cannot fail.
    let Ok(value) = HeaderValue::from_str(&id) else {
        return next.run(request).await;
    };

    request.headers_mut().insert(HEADER, value.clone());
    let mut response = next.run(request).await;
    response.headers_mut().insert(HEADER, value);
    response
}

/// Opens the request span with the request's ID for `TraceLayer`.
#[derive(Clone, Copy, Debug, Default)]
pub struct RequestSpan;

impl<B> MakeSpan<B> for RequestSpan {
    fn make_span(&mut self, request: &axum::http::Request<B>) -> Span {
        let request_id = request
            .headers()
            .get(&HEADER)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();

        // ERROR keeps the span enabled at every LOG_LEVEL, so even warn and
        // error lines carry request_id. Span levels only filter spans.
        tracing::error_span!("request", request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_ids_are_kept() {
        assert!(is_valid("client-id_1.2-ABC"));
        assert!(is_valid(&"a".repeat(128)));
    }

    #[test]
    fn invalid_ids_are_replaced() {
        assert!(!is_valid(""));
        assert!(!is_valid(&"a".repeat(129)));
        assert!(!is_valid("bad id;<script>"));
        assert!(!is_valid("tab\tid"));
    }
}
