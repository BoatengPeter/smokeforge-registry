//! JSON request bodies that notice fields the request type does not declare.

use std::str::FromStr;

use axum::{
    body::Bytes,
    extract::{FromRequest, MatchedPath, Request},
    http::StatusCode,
};
use serde::de::DeserializeOwned;

use crate::{error::AppError, metrics::Metrics, response::FieldError};

/// What happens to a JSON field the request type does not declare. Run in
/// `Log` until no warnings appear, then switch to `Reject`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnknownFields {
    /// Accept the request and log the field.
    #[default]
    Log,
    /// Refuse the request with 400 `unknown_field`.
    Reject,
}

impl FromStr for UnknownFields {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "log" => Ok(Self::Log),
            "reject" => Ok(Self::Reject),
            _ => Err("JSON_UNKNOWN_FIELDS must be log or reject".to_owned()),
        }
    }
}

/// Extracts a JSON body, answering every failure with problem details.
pub struct ValidJson<T>(pub T);

impl<S, T> FromRequest<S> for ValidJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let RawJson { value, .. } = RawJson::from_request(request, state).await?;

        Ok(Self(value))
    }
}

/// Like [`ValidJson`], and keeps the raw bytes for request fingerprints.
pub struct RawJson<T> {
    /// The decoded body.
    pub value: T,
    /// The body exactly as received.
    pub bytes: Bytes,
}

impl<S, T> FromRequest<S> for RawJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let mode = request
            .extensions()
            .get::<UnknownFields>()
            .copied()
            .unwrap_or_default();
        let metrics = request.extensions().get::<Metrics>().cloned();
        let route = request
            .extensions()
            .get::<MatchedPath>()
            .map(|path| path.as_str().to_owned())
            .unwrap_or_default();

        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|rejection| {
                if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    AppError::request_too_large()
                } else {
                    AppError::invalid_request("The request body could not be read.")
                }
            })?;
        let value = decode(&bytes, mode, &route, metrics.as_ref())?;

        Ok(Self { value, bytes })
    }
}

fn decode<T: DeserializeOwned>(
    bytes: &[u8],
    mode: UnknownFields,
    route: &str,
    metrics: Option<&Metrics>,
) -> Result<T, AppError> {
    let mut unknown = None;
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let value = serde_ignored::deserialize(&mut deserializer, |path| {
        let path = path.to_string();
        let field = path.rsplit('.').next().unwrap_or_default().to_owned();

        unknown.get_or_insert(field);
    });

    if let Some(field) = unknown {
        if let Some(metrics) = metrics {
            metrics.count_unknown_json_field(match mode {
                UnknownFields::Log => "logged",
                UnknownFields::Reject => "rejected",
            });
        }

        tracing::warn!(field = %field, route, mode = ?mode, "unknown json field");

        if mode == UnknownFields::Reject {
            return Err(AppError::unknown_field(field));
        }
    }

    value.map_err(|error| decode_error(&error))
}

/// A missing field is a well-formed but invalid request (422); anything else
/// that fails to decode is malformed (400).
fn decode_error(error: &serde_json::Error) -> AppError {
    let message = error.to_string();
    let missing = message
        .strip_prefix("missing field `")
        .and_then(|rest| rest.split('`').next());

    match missing {
        Some(field) => {
            AppError::validation(vec![FieldError::new(field, "This field is required.")])
        }
        None => AppError::invalid_request("The request could not be parsed."),
    }
}
