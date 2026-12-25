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
  `env`, and `version`; readable lines only when `APP_ENV=development`.
- One `server started` line (address and enabled features) and one
  `server stopped` line.
- `X-Request-ID` on every response: a valid incoming ID is kept, anything else
  becomes a UUIDv7. Lines logged inside `withApi` carry `request_id`.
- One `http request` line per `withApi` request with `http.request.method`,
  `http.route`, `http.response.status_code`, `duration_ms`, `request_id`, and
  `client.address`; info below 400, warn for 4xx, error for 5xx. Successful
  probes are not logged. `LOG_REQUESTS=false` turns it off, and
  `TRUSTED_PROXIES` decides when `X-Forwarded-For` sets `client.address`.
- OpenTelemetry instrumentation through the API only: a server span per
  `withApi` request that continues an incoming `traceparent`, `trace_id` and
  `span_id` on log lines, `http.server.request.duration`, and
  `http.server.active_requests`. Nothing is recorded or exported without the
  `observability` feature.
- With the `observability` feature: a local Grafana stack for development, started
  by `make docker-up` with the `docker` feature, with SLO burn-rate alerts,
  saturation warnings, and a golden-signals dashboard. Add your own rules,
  dashboards, and scrape targets under `deploy/observability`.
- With the `observability` feature: every process reports its own
  `service.instance.id`, a random UUID by default, so the metrics of replicas do
  not collide. `OTEL_RESOURCE_ATTRIBUTES=service.instance.id=...` overrides it.
- `OTEL_RESOURCE_ATTRIBUTES` works the same in every stack: values are
  percent-decoded, a malformed entry is skipped with a warning, and only
  `service.instance.id` can replace an attribute the app sets.
- The `server started` line's `features` also lists the smokeforge features the
  project was generated with.
- Unexpected Route Handler errors are logged as `panic recovered` with their
  stack and `request_id`.
- With the `error-tracking:sentry` feature: unhandled server and browser errors are
  sent to Sentry once `SENTRY_DSN` is set, one event each, with the release,
  environment, `request_id`, and route, and the trace ID when `observability` is
  on. Request headers, bodies, and query strings are never sent, and secrets are
  redacted as in the logs. See `docs/ERROR_TRACKING.md`.
- With the `auth:bff` feature: accounts with two-factor authentication on can sign
  in. The sign-in screen asks for a code or a recovery code after the password.
- `pnpm lint` fails on native controls (raw buttons, inputs, selects, textareas,
  checkboxes, radios, file and date boxes, `<details>`, `<datalist>`) and on shadcn's
  `native-select`. Each message names the shadcn component to use and its command.
  Only the landing page's carousel and menu keep their own buttons.
- One date and time formatter, `src/lib/format/date.ts`. `NEXT_PUBLIC_APP_LOCALE`
  (default `en-US`) and `NEXT_PUBLIC_APP_TIME_ZONE` (default `UTC`) set its output
  for the server and the browser. They are fixed at build time, and an invalid value
  stops the build.
- `docs/ARCHITECTURE.md`: code map, request flow, and change guide.

### Changed

- With the `auth:bff` feature: the sign-in, sign-up, and second-factor forms and the
  sign-out button use the shadcn/ui `Input`, `Label`, and `Button`.
- With the `auth:bff` feature: when a second factor is needed, `/api/auth/login`
  answers `202` with `{ "data": { "status": "second_factor_required" } }` instead of
  a `401 mfa_required` error.
- An invalid `LOG_LEVEL` or `APP_ENV` stops the server at startup.
  `LOG_LEVEL` accepts `debug`, `info`, `warn`, `error`, and `silent`.
- `withApi` takes the route pattern first: `withApi("/api/health", handler)`.
  A test fails when it does not match the Route Handler's folder.
- The `started processing request` debug line is gone; the request line
  replaces it.
- With the `docker` feature: the image build takes `NEXT_PUBLIC_APP_URL` and stops without
  it. Compose passes it from `.env`; with `docker build` use `--build-arg`.

### Security

- Log redaction now works at any depth and in any case, and covers child
  logger bindings. Pino's own `redact` matched only a few top-level keys.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
