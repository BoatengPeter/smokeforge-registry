use axum::http::{HeaderValue, StatusCode, header};
use thiserror::Error;

use crate::{
    error_tracking::{self, Failure, Stack},
    response::{self, FieldError},
};

/// The code of an unexpected error. Only errors with this code are reported.
const INTERNAL_ERROR: &str = "internal_error";

/// Application error that converts into an RFC 9457 response.
#[derive(Debug, Error)]
#[error("{title}: {detail}")]
#[must_use]
pub struct AppError {
    status: StatusCode,
    code: &'static str,
    title: &'static str,
    detail: String,
    fields: Vec<FieldError>,
    retry_after: Option<u64>,
    stack: Stack,
}

impl AppError {
    /// Creates a typed application error.
    pub fn new(
        status: StatusCode,
        code: &'static str,
        title: &'static str,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            status,
            code,
            title,
            detail: detail.into(),
            fields: Vec::new(),
            retry_after: None,
            stack: if code == INTERNAL_ERROR {
                Stack::capture()
            } else {
                Stack::default()
            },
        }
    }

    /// Creates a 422 validation error with field-level details.
    pub fn validation(fields: Vec<FieldError>) -> Self {
        Self {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code: "validation_failed",
            title: "Validation failed",
            detail: "One or more fields are invalid.".to_owned(),
            fields,
            retry_after: None,
            stack: Stack::default(),
        }
    }

    /// Tells the client how many seconds to wait before retrying.
    pub fn with_retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds);
        self
    }

    /// Returns the stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Creates a 400 error for a request that could not be parsed.
    pub fn invalid_request(detail: impl Into<String>) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Invalid request",
            detail,
        )
    }

    /// Creates a 400 error for a JSON field the endpoint does not declare.
    pub fn unknown_field(field: String) -> Self {
        let mut error = Self::new(
            StatusCode::BAD_REQUEST,
            "unknown_field",
            "Unknown field",
            "The request contains a field this endpoint does not accept.",
        );
        error.fields = vec![FieldError::new(field, "This field is not recognized.")];
        error
    }

    /// Creates a 413 error.
    pub fn request_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_too_large",
            "Request too large",
            "The request body exceeds the configured limit.",
        )
    }

    /// Creates a 429 error.
    pub fn rate_limited(retry_after: u64) -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Too many requests",
            "The request rate limit was exceeded.",
        )
        .with_retry_after(retry_after)
    }

    /// Creates a 504 error for a request that ran out of budget.
    pub fn request_timeout() -> Self {
        Self::new(
            StatusCode::GATEWAY_TIMEOUT,
            "request_timeout",
            "Request timed out",
            "The request exceeded its time budget.",
        )
    }

    /// Creates a 401 unauthorized error.
    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Unauthorized",
            detail,
        )
    }

    /// Creates a 404 not-found error.
    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "Not found", detail)
    }

    /// Creates a 500 internal error.
    pub fn internal(detail: impl Into<String>) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            INTERNAL_ERROR,
            "Internal server error",
            detail,
        )
    }
}

impl axum::response::IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        if self.code == INTERNAL_ERROR {
            error_tracking::report(Failure::Error {
                detail: &self.detail,
                stack: self.stack.get(),
            });
        }

        let mut problem =
            response::ProblemDetails::new(self.status, self.code, self.title, self.detail);

        if !self.fields.is_empty() {
            problem = problem.with_errors(self.fields);
        }

        let mut response = response::problem_response(problem);

        if let Some(seconds) = self.retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }

        response
    }
}
