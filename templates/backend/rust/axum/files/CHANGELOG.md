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
- Calls to the selected features' dependencies (PostgreSQL, Redis, RabbitMQ,
  Meilisearch, object storage, Google sign-in, and Resend) are client spans,
  jobs link back to the trace that queued them, and each scheduled run is a
  trace. `docs/OBSERVABILITY.md` lists them; they too need the `observability`
  feature.
- With the `observability` feature: a local Grafana stack for development, started
  by `make docker-up` with the `docker` feature, with SLO burn-rate alerts,
  saturation warnings, and a golden-signals dashboard. Add your own rules,
  dashboards, and scrape targets under `deploy/observability`.
- With a `backup` feature: a PostgreSQL metrics exporter, alerts when WAL
  archiving fails or goes stale, and a backup dashboard. Two more alerts page when the
  database or the exporter is down for five minutes. The exporter logs in as a
  `pg_monitor` role with its own password (`POSTGRES_EXPORTER_PASSWORD`), and
  `POSTGRES_IMAGE` picks the PostgreSQL image to build on: glibc-based for
  `backup:wal-g`, Alpine-based for `backup:pgbackrest`.
- With the `observability` feature: every process reports its own
  `service.instance.id`, a random UUID by default, so the metrics of replicas do
  not collide. `OTEL_RESOURCE_ATTRIBUTES=service.instance.id=...` overrides it.
- `OTEL_RESOURCE_ATTRIBUTES` works the same in every stack: values are
  percent-decoded, a malformed entry is skipped with a warning, and only
  `service.instance.id` can replace an attribute the app sets.
- The `server started` line's `features` also lists the smokeforge features
  the project was generated with.
- With the `error-tracking:sentry` feature: panics and unexpected errors are
  sent to Sentry once `SENTRY_DSN` is set, one event each, with the release,
  environment, `request_id`, and route, and the trace ID when `observability` is
  on. Request headers, bodies, and query strings are never sent, and secrets are
  redacted as in the logs. See `docs/ERROR_TRACKING.md`.
- With the `error-tracking:sentry` and `queue:rabbitmq` features: each failed job
  attempt and each failed scheduled run is one Sentry event, with the job's type,
  attempt, and trace ID, and never its payload.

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
- With the `queue:rabbitmq` feature: a job handler that panics fails its job, which
  is then retried or dead-lettered. It used to stop the worker.
- `QueueError` has a new variant, `Caused`, which keeps the error behind a failed
  job. Build it with `QueueError::caused("what you did", error)`. Code that matches
  every variant needs a new arm. With `search:meilisearch`,
  `SearchError::Unavailable` holds the error too instead of its text:
  `SearchError::Unavailable("engine down".into())`.
- `StoreError` of the rate limiter has a new variant, `Fallback`: a decision made
  with in-process limits.
- With the `cache:redis` feature: a `REDIS_URL` that cannot be parsed stops the
  startup.
- `/docs` and `/openapi.json` are off in production. `API_DOCS_ENABLED=true` turns
  them on again.

### Fixed

- Events without a message, such as SQLx query events, use their target as
  `msg` instead of `null`.
- The worker and the scheduler connect when `RABBITMQ_URL` ends in a bare `/`,
  as the default does. It means the default vhost; it was read as an empty one,
  which RabbitMQ refuses.
- Spans are no longer lost after a library asks `tracing` whether a log level is
  enabled, as SQLx does after a query. The next span on that thread was dropped.
- Object storage works on a port that is not the default, as in local
  development. The port was missing from the signature, so uploads got a 403.
- A job that ran out of time has `error.type=timeout` on its span instead of
  `_OTHER`.
- With the `cache:redis` feature: an API that started without Redis shares its rate
  limits as soon as Redis is reachable. It used to need a restart. Until then its
  in-process limits count in `http.server.rate_limit.store_errors`.
- With the `totp` feature: the routes under `/api/v1/auth/totp` answer. They were
  documented but never mounted, so nobody could turn on two-factor sign-in.

### Security

- With the `totp` feature: a login challenge is good for one checked code. After a
  right or a wrong code it is refused, on every instance. Run the new migration
  before you deploy; sign-ins that are waiting for a code during the deploy have to
  start again.
- With the `auth:jwt` feature: the API does not start in production while
  `JWT_SECRET` is the public value of `.env.example`.
- With the `totp` feature: two-factor secrets are encrypted in the database, with
  the new required setting `TOTP_ENCRYPTION_KEY`. `make db-migrate` encrypts the ones that
  are there. The previous version cannot read them, so stop it first; see
  `docs/TOTP.md`.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
