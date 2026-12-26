# Architecture

This project uses a hexagonal (ports and adapters) architecture. The domain is
independent of Gin, the database, and outbound clients.

## Request flow

```mermaid
flowchart LR
    Request --> Middleware[internal/httpapi middleware]
    Middleware --> Handler[generated OpenAPI handler]
    Handler --> App[internal/app facade]
    App --> Port[inbound port]
    Port --> Service[service implementation]
    Service --> Domain[domain types]
    Domain --> Response
```

## Packages

| Package | Responsibility |
| --- | --- |
| `cmd/api` | Reads config, builds the logger, wires adapters, starts and stops HTTP. |
| `internal/httpapi` | Primary Gin adapter, middleware, generated server interface, docs. |
| `internal/response` | Success response helpers and RFC 9457 error responses. |
| `internal/app` | Adapts inbound ports to the HTTP transport. |
| `internal/port` | Inbound application contracts. |
| `internal/service` | Application implementation of inbound ports. |
| `internal/domain` | Pure domain types and invariants. |
| `internal/config` | Typed environment configuration and validation. |
| `internal/logging` | Zap configuration (log baseline), redaction, and the request logger in the context. |
| `internal/telemetry` | Helpers for the spans of outgoing calls, through the OpenTelemetry API. The `observability` feature adds the SDK and OTLP export, and their modules. |
| `internal/errortracking` | Receives panics and unexpected errors. The `error-tracking` feature adds the Sentry client; without it nothing happens. |
| `internal/server` | HTTP and pprof listeners, graceful shutdown. |
| `internal/version` | Build metadata. |

## Boundaries

- `domain` never imports Gin, SQL, or infrastructure packages.
- Ports belong where consumed; adapters implement them.
- No business logic in HTTP handlers.
- No global mutable state or `init()`.
- Context flows from the request through every call.
- Errors are returned with context and mapped to RFC 9457 at the boundary.

## Swagger and contract

`internal/swagger/openapi.yaml` is the base contract. Each documented feature
registrar contributes another OpenAPI document. At startup the server merges
them into `/openapi.json` and serves Swagger UI at `/docs`.

## Process lifecycle

`cmd/api/main.go` is the composition root. It loads configuration, builds the
logger, creates the signal-aware context, constructs database and feature
dependencies, builds the router, starts the server, and cleans up resources.
It contains no business logic, SQL, route handlers, or middleware bodies.

`internal/server/server.go` owns the process lifecycle. It binds the HTTP and
optional pprof listeners, configures server timeouts, serves the injected
`http.Handler`, and performs bounded graceful shutdown. It does not know about
Gin, auth, PostgreSQL, or feature packages.

Dependencies flow one way:

```text
main.go
  → config + logger
  → telemetry.Start (observability feature only)
  → database / feature adapters
  → services and handlers
  → httpapi.New(cfg, logger, options...)
  → server.New(cfg, logger, handler)
```

Constructors receive what they need. Feature routes are injected through
`httpapi.WithRegistrar`; readiness and application dependencies use
`httpapi.WithReadiness` and `httpapi.WithPinger`. Do not create services or
handlers inside `server.go`.

## Middleware

Global middleware is wired exactly once, in `internal/httpapi/router.go` inside
`httpapi.New`. The order is:

```text
Telemetry
  → RequestID
  → RequestLogger
  → Recovery
  → SecurityHeaders
  → CORS
  → BodyLimit
  → Deadline
  → RateLimit
  → generated and feature routes
```

- `Telemetry` starts the server span (continuing an incoming `traceparent`)
  and records `http.server.request.duration` and `http.server.active_requests`
  through the OpenTelemetry API; it is a no-op without the `observability`
  feature, and it skips probes. It runs first, so the span covers the whole
  request and the request logger can carry `trace_id` and `span_id`.
- `RequestID` keeps a valid incoming `X-Request-ID` or creates a UUIDv7, sets
  the response header, and stores a logger carrying `request_id` in the
  request context (`logging.FromContext`).
- `RequestLogger` (skipped when `LOG_REQUESTS=false`) emits one `http request`
  line per request with the route pattern, status, duration, request ID, and
  client address; its level follows the status, and successful probes are
  skipped.
- `Recovery` uses `gin.CustomRecovery`, logs the panic, its stack, and the route
  pattern, and returns an RFC 9457 500 response.
- `SecurityHeaders` sets defensive browser headers, and `X-Robots-Tag: noindex, nofollow`
  so that search engines list nothing of the API; HSTS is added in production.
- `CORS` handles preflight and actual cross-origin requests before body or rate
  limiting so browser clients can read those errors.
- `BodyLimit` rejects oversized bodies, declared or cut off while reading.
- `Deadline` attaches the route's time budget and returns 504 when it runs out. A
  5xx reported after the deadline becomes the 504 too.
- `RateLimit` applies the named policies and resolves the caller itself, because
  it runs before route-level auth.

Middleware dependencies come from injected configuration and the logger. The
middleware constructors have no package-global mutable state. Add global
middleware in `httpapi.New`; add route-specific middleware in the owning
registrar.
