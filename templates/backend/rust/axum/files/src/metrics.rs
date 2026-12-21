//! Every metric the API records, created once through the OpenTelemetry API.
//! Nothing is recorded or exported unless the `observability` feature installs
//! the SDK.
//!
//! Names and attributes are the same in every smokeforge stack: semantic
//! conventions where one exists, the same dotted style elsewhere. Attributes
//! stay low-cardinality: route patterns and fixed outcomes, never raw paths,
//! IDs, or user input.

use opentelemetry::{
    KeyValue, global,
    metrics::{Counter, Histogram, Meter, UpDownCounter},
};

/// Names the API's meter and tracer in exported telemetry.
pub const INSTRUMENTATION_SCOPE: &str = env!("CARGO_PKG_NAME");

/// Advisory buckets of `http.server.request.duration`, in seconds, from the
/// OpenTelemetry semantic conventions.
const DURATION_BUCKETS: [f64; 14] = [
    0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1.0, 2.5, 5.0, 7.5, 10.0,
];

/// The API's instruments. Clone is cheap.
#[derive(Clone, Debug)]
pub struct Metrics {
    /// `http.server.request.duration`, in seconds.
    pub(crate) request_duration: Histogram<f64>,
    /// `http.server.active_requests`.
    pub(crate) active_requests: UpDownCounter<i64>,
    /// `app.ping.calls`, the worked example of a business metric.
    pub(crate) ping_calls: Counter<u64>,
    rate_limit_decisions: Counter<u64>,
    rate_limit_store_errors: Counter<u64>,
    unknown_json_fields: Counter<u64>,
}

impl Metrics {
    /// Creates the instruments on `meter`.
    #[must_use]
    pub fn new(meter: &Meter) -> Self {
        Self {
            request_duration: meter
                .f64_histogram("http.server.request.duration")
                .with_unit("s")
                .with_description("Duration of HTTP server requests.")
                .with_boundaries(DURATION_BUCKETS.to_vec())
                .build(),
            active_requests: meter
                .i64_up_down_counter("http.server.active_requests")
                .with_unit("{request}")
                .with_description("Number of active HTTP server requests.")
                .build(),
            ping_calls: meter
                .u64_counter("app.ping.calls")
                .with_unit("{call}")
                .with_description("Ping calls, by outcome (success or failure).")
                .build(),
            rate_limit_decisions: meter
                .u64_counter("http.server.rate_limit.decisions")
                .with_unit("{decision}")
                .with_description(
                    "Rate limit decisions, by policy and outcome (allowed or limited).",
                )
                .build(),
            rate_limit_store_errors: meter
                .u64_counter("http.server.rate_limit.store_errors")
                .with_unit("{error}")
                .with_description("Rate limit store failures, by policy; each request was allowed.")
                .build(),
            unknown_json_fields: meter
                .u64_counter("http.server.unknown_json_fields")
                .with_unit("{field}")
                .with_description(
                    "Undeclared JSON request fields, by outcome (logged or rejected).",
                )
                .build(),
        }
    }

    /// Counts one rate-limit decision; `outcome` is `allowed` or `limited`.
    pub(crate) fn count_rate_limit(&self, policy: &'static str, outcome: &'static str) {
        self.rate_limit_decisions.add(
            1,
            &[
                KeyValue::new("policy", policy),
                KeyValue::new("outcome", outcome),
            ],
        );
    }

    /// Counts one request let through because the limiter's store failed.
    pub(crate) fn count_rate_limit_store_error(&self, policy: &'static str) {
        self.rate_limit_store_errors
            .add(1, &[KeyValue::new("policy", policy)]);
    }

    /// Counts one undeclared JSON field; `outcome` is `logged` or `rejected`.
    pub(crate) fn count_unknown_json_field(&self, outcome: &'static str) {
        self.unknown_json_fields
            .add(1, &[KeyValue::new("outcome", outcome)]);
    }
}

/// Uses the global meter provider, which is a no-op until an SDK is installed.
/// Create it after the SDK: the global provider does not delegate later.
impl Default for Metrics {
    fn default() -> Self {
        Self::new(&global::meter(INSTRUMENTATION_SCOPE))
    }
}
