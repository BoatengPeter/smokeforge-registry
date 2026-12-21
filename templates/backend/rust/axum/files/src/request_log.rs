//! The log baseline's request line: one `http request` event per request with
//! `http.request.method`, `http.route` (the matched pattern, never the raw
//! path), `http.response.status_code`, `duration_ms`, and `client.address`.
//! It is written inside the request span, so it also carries `request_id`.
//!
//! The level follows the status: info below 400, warn for 4xx, error for 5xx.
//! Successful `/healthz` and `/readyz` probes are skipped. The client address
//! honours forwarding headers only from `TRUSTED_PROXIES`. Query strings,
//! headers, and bodies are never logged.

use std::{sync::Arc, time::Instant};

use axum::{
    extract::{MatchedPath, Request, State},
    middleware::Next,
    response::Response,
};

use crate::{
    config::Config,
    ratelimit::{Network, client_ip},
};

/// Probe routes whose successful requests are not logged.
const PROBES: [&str; 2] = ["/healthz", "/readyz"];

/// Settings for [`log`]; cheap to clone.
#[derive(Clone, Debug)]
pub struct RequestLog {
    trusted_proxies: Arc<[Network]>,
}

impl RequestLog {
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
}

/// Writes the request line after the response is ready.
pub async fn log(State(settings): State<RequestLog>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned());
    let client = client_ip(&request, &settings.trusted_proxies).map(|address| address.to_string());

    let response = next.run(request).await;

    let status = response.status().as_u16();
    let is_probe = route
        .as_deref()
        .is_some_and(|route| PROBES.contains(&route));
    if is_probe && status < 400 {
        return response;
    }

    let duration_ms = started.elapsed().as_secs_f64() * 1000.0;

    macro_rules! request_line {
        ($level:ident) => {
            tracing::$level!(
                http.request.method = %method,
                http.route = route.as_deref(),
                http.response.status_code = status,
                duration_ms,
                client.address = client.as_deref(),
                "http request"
            )
        };
    }

    match status {
        500.. => request_line!(error),
        400..=499 => request_line!(warn),
        _ => request_line!(info),
    }

    response
}
