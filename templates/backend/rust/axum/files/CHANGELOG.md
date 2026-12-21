# Changelog

What changed in this app, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Add an entry under **Unreleased** in the same change as the code. Write what a
user or operator notices, not which files moved. On release, rename Unreleased
to the version and date, and start a new one.

## [Unreleased]

### Added

- Project scaffolded with smokeforge.
- Log baseline: JSON lines on stdout with `time`, `level`, `msg`, `service`,
  `env`, and `version`; console format only when `APP_ENV=development`.
- One `server started` line (address and enabled features) and one
  `server stopped` line.
- Every log line of a request carries `request_id`.
- One `http request` line per request with `http.request.method`,
  `http.route`, `http.response.status_code`, `duration_ms`, `request_id`, and
  `client.address`; info below 400, warn for 4xx, error for 5xx. Successful
  health and readiness probes are not logged. `LOG_REQUESTS=false` turns it
  off.
- Log redaction: credential headers are dropped and secret-looking keys are
  censored at any depth, in any case, in JSON and console output.
- Panics are logged at error level with the stack: `panic recovered` with
  `request_id` inside a request, `panic` anywhere else.
- OpenTelemetry instrumentation through the API only: a server span per
  request that continues an incoming `traceparent`, `trace_id` and `span_id`
  on request log lines, `http.server.request.duration`,
  `http.server.active_requests`, rate-limit decision and store-error counters,
  and `http.server.unknown_json_fields`. Nothing is recorded or exported
  without the `observability` feature.
- The `server started` line's `features` also lists the smokeforge features
  the project was generated with.

### Changed

- A malformed or oversized incoming `X-Request-ID` is replaced by a UUIDv7
  instead of being passed through.
- An invalid `LOG_LEVEL` fails startup with a config error. `LOG_LEVEL` is a
  level (`debug`, `info`, `warn`, `error`), not a filter directive.
- `tower-http`'s own request events (`started processing request`,
  `finished processing request`, `response failed`) are gone; the request line
  replaces them.
- The development console format is the log baseline's own `key=value` format,
  without colours, so it is redacted too.

### Fixed

- Events without a message, such as SQLx query events, use their target as
  `msg` instead of `null`.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
