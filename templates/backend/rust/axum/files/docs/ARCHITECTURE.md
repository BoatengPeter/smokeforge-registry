# Architecture

The API is one crate with domain-oriented modules. `main` wires configuration,
telemetry, state, and the Axum application. `lib` exposes the router for
network-free tests. Health, database, and auth concerns live in their own
modules instead of a shared technical-layer directory.

## Code map

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Loads config, starts telemetry, builds state/router, serves, and shuts down. |
| `src/lib.rs` | Public crate composition: router, middleware order, OpenAPI, and test entrypoint. |
| `src/config.rs` | The only environment reader; typed values are validated before binding. |
| `src/error.rs` | `AppError`, stable error codes, and the `IntoResponse` boundary. |
| `src/response.rs` | Success helpers, RFC 9457 `ProblemDetails`, field errors, and response finalization. |
| `src/state.rs` | Cheaply cloneable `AppState` and the readiness trait. |
| `src/telemetry.rs` | Log baseline: JSON lines on stdout with shared field names; console format in development. |
| `src/telemetry/` | Spans of calls to dependencies (`TracedCall`, `send`), through the OpenTelemetry API, and the in-memory recorder of the unit tests. |
| `src/request_id.rs` | Keeps a valid incoming `X-Request-ID` or creates a UUIDv7. |
| `src/request_telemetry.rs` | Opens the request span (continuing an incoming `traceparent`), which carries `request_id`, `trace_id`, and `span_id` onto every log line, and records `http.server.request.duration` and `http.server.active_requests`. |
| `src/metrics.rs` | Creates every metric instrument once, through the OpenTelemetry API. |
| `src/observability/` | OpenTelemetry SDK, OTLP export, and process metrics, added by the `observability` feature; `Cargo.toml` always pins their crates. |
| `src/request_log.rs` | Writes one `http request` line per request with the route pattern, status, duration, and client address; level follows the status, successful probes are skipped, and `LOG_REQUESTS=false` removes it. |
| `src/health/` | Liveness and readiness routes. |
| `tests/` | HTTP integration tests and shared test helpers. |

Feature overlays add a self-contained module under the relevant domain:
`db/`, `auth/`, `cache/`, `queue/`, `media/`, `search/`, `scheduler/`, or
`observability/`. Do not add generic
`handlers/`, `services/`, or `models/` directories.

## Request flow

```mermaid
flowchart LR
    Client --> Axum
    Axum --> Middleware[Request ID, trace, CORS, limits, timeout, rate limit]
    Middleware --> Routes[Health / Auth / Media / Search]
    Routes --> Services[Domain services]
    Services --> DB[(PostgreSQL)]
    Services --> Redis[(Redis)]
    Services --> S3[(S3 / MinIO / R2)]
    Services --> Meili[(Meilisearch)]
    Services --> Response[crate::response]
```

The request ID is assigned first, then `TraceLayer` opens the request span, so
the span covers every other layer. Inside it, `request_telemetry::measure`
records the request metrics and `request_log::log` writes the request line. The
span and the metrics go through the OpenTelemetry API, which is a no-op without
the `observability` feature; probes are neither traced nor measured. With the
feature, `telemetry::start` installs the SDK before the subscriber, and `main`
calls it before it connects to anything or builds the router, because they read
the global providers once. `Telemetry::stop` flushes it last. The worker and the
scheduler do the same.

## Error response flow

```mermaid
flowchart LR
    Handler --> AppError
    AppError --> ProblemDetails
    ProblemDetails --> ProblemResponse[application/problem+json]
    ProblemResponse --> Finalizer[finalize_problem]
    Finalizer --> Client
```

The base middleware stack ends in `response::finalize_problem`. It reads the
request path and `X-Request-ID` and injects `instance` and `request_id` without
each handler repeating that logic. Problem bodies are bounded before JSON
parsing; malformed or oversized problem bodies are returned unchanged.

## Extension points

| Change | Where |
| --- | --- |
| New endpoint | Domain route module under `src/<domain>/routes.rs`; merge it in `main.rs` or the feature router. |
| New error kind | Add a constructor in `src/error.rs`; return `AppError` from the service/route boundary. |
| New success response | Use `crate::response::{ok, created, accepted, json, no_content}`. |
| New response extension | Add it to `ProblemDetails` and cover it in `src/response.rs` tests. |
| Middleware | Add it in `lib.rs` `app()` and preserve request-ID/finalizer ordering. |
| OpenAPI | Add a `#[utoipa::path]` schema and include it in the domain `document()` or base `ApiDoc`. |
| Metric | Add the instrument to `src/metrics.rs`; take it in a handler with `Extension<Metrics>`. |
| Environment setting | Add it to `src/config.rs`, `.env.example`, and the validation tests. |

## Boundaries

- Handlers stay thin; application logic belongs in services, infrastructure
  behind consumer-owned interfaces.
- No `unwrap`/`expect` in production request paths.
- Never hold locks across `.await`; use `tokio` primitives and bounded work.
- Keep `AppState` cheap to clone.
- Parameterized SQL only.
- Error details are safe for clients; never include secrets, SQL, or internal
  paths in `detail`.
- Return RFC 9457 `application/problem+json`; never hand-build error JSON.
