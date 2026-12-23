# Error tracking

The API, the worker, and the scheduler send the failures nobody handled to [Sentry](https://sentry.io), so you
see them grouped, counted, and with their stack. It is off until you set a DSN and
works with or without the `observability` feature.

## Turn it on

1. Create a Rust project in Sentry and copy its DSN.
2. Set `SENTRY_DSN` where the API, the worker, and the scheduler run. Leave it empty on your machine and in tests.
3. Raise `version` in `Cargo.toml` with each release. Sentry shows it as the release.

Each process logs one line at startup: `error tracking enabled`, or
`error tracking disabled` with the reason. A value that is not a DSN stops the
startup with an error that names `SENTRY_DSN` and does not print the value.

| Setting | Default | Meaning |
| --- | --- | --- |
| `SENTRY_DSN` | empty | Where events go. Empty sends nothing. |
| `APP_ENV` | see `.env.example` | The environment of every event. |
| `SHUTDOWN_TIMEOUT_SECONDS` | see `.env.example` | How long a stopping process may take to send what is pending. |

## What is reported

| What happens | Event |
| --- | --- |
| Code panics, in a request or anywhere else | One, level `fatal`, with the stack of the panic |
| A handler returns `AppError::internal` | One, level `error`, with the stack of the place that created the error |
| A 4xx, or a 5xx you answer on purpose | None |
| A queued job fails, with an error or a panic | One for each failed attempt, also when it will be retried |
| A scheduled run fails | One for each run |
| A message is malformed or has an unknown job type | None, only a log line |
| The request was cancelled or ran out of time | None |

`AppError::internal` keeps only the text you give it, not the error behind it. Say
what you were doing (`"could not load the order"`), so events can be told apart.

A job's event has no stack, because an error does not record where it was created.
Wrap errors with what you were doing: `QueueError::caused("send invoice", error)`.

## What an event holds

- The release, the environment, and the host name.
- The tags `request_id`, `http.request.method`, and `http.route` (the pattern, such as
  `/items/{id}`). Search the logs for the same `request_id`.
- For a job: the tags `app.job.type` and `app.job.attempt` (from 0; always 0 for a
  scheduled run) instead of the request's. The payload is never sent.
- With `observability` on, the trace ID of the request, job, or run. Search your traces for it.
  Without it there is no trace ID. Sentry's own tracing stays off: OpenTelemetry
  does that job.

Events never hold the client's address, headers, cookies, the query string, or the
body. Everything with keys (contexts, extras, tags, and breadcrumbs) goes through the
same redaction as the logs: credential headers are dropped, and values of keys such
as `password` and `token` become `[REDACTED]`.

**Error and panic messages are sent as they are.** Never put a secret or personal
data in one.

## Add your own context

Every request has its own Sentry scope, so what you add stays with that request:

```rust
sentry::configure_scope(|scope| scope.set_tag("plan", "free"));
```

Jobs have no scope of their own: the worker runs one after another, and what
`configure_scope` adds stays for the later ones. In a job use `sentry::with_scope`.

A task you start with `tokio::spawn` does not inherit the scope. Give it one with
`sentry::SentryFutureExt::bind_hub`.

## Check it

Point `SENTRY_DSN` at a test project, add a route that panics, and call it. One event
must arrive, with your environment, your release, and the `request_id` of the
response's `X-Request-ID` header. Remove the route again.

A release build has no line numbers unless `Cargo.toml` asks for them:

```toml
[profile.release]
debug = "line-tables-only"
```

## Remove it

`smokeforge remove error-tracking:sentry` needs a smokeforge newer than v0.3.13.
Older ones refuse, because they cannot take the dependency out again. Adding and
removing the feature rewrites `Cargo.toml` in smokeforge's own layout, which drops
its comments.
