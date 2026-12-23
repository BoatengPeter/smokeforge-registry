# Error tracking

The API, the worker, and the scheduler send the failures nobody handled to [Sentry](https://sentry.io), so you
see them grouped, counted, and with their stack. It is off until you set a DSN and
works with or without the `observability` feature.

## Turn it on

1. Create a Go project in Sentry and copy its DSN.
2. Set `SENTRY_DSN` where the API, the worker, and the scheduler run. Leave it empty on your machine and in tests.
3. Give the build a version, for example `make build VERSION=1.4.0`. Sentry shows it
   as the release. Without it every release is called `dev`.

Each process logs one line at startup: `error tracking enabled`, or
`error tracking disabled` with the reason. A value that is not a DSN stops the
startup with an error that names `SENTRY_DSN` and does not print the value.

| Setting | Default | Meaning |
| --- | --- | --- |
| `SENTRY_DSN` | empty | Where events go. Empty sends nothing. |
| `APP_ENV` | `development` | The environment of every event. |
| `SHUTDOWN_TIMEOUT` | see `.env.example` | How long a stopping process may take to send what is pending. |

## What is reported

| What happens | Event |
| --- | --- |
| A handler panics | One, level `fatal`, with the stack of the panic |
| A handler answers with `response.WriteInternalError` | One, level `error`, with the error and the errors it wraps |
| A 4xx, or a 5xx you answer on purpose | None |
| A queued job fails, with an error or a panic | One for each failed attempt, also when it will be retried |
| A scheduled run fails | One for each run |
| A message is malformed or has an unknown job type | None, only a log line |
| The request was cancelled or ran out of time, or the worker is stopping | None |

A Go error does not record where it was created, so its stack is the one of the
`WriteInternalError` call. Wrap errors with what you were doing
(`fmt.Errorf("load order: %w", err)`) to tell them apart.

A job that runs out of a time limit of its own is a failed job, and is reported.

To report an error you handle yourself, call
`errortracking.ReportError(ctx, err)` with the request's context.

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
body. Everything with keys (contexts, tags, and breadcrumbs) goes through the same
redaction as the logs: credential headers are dropped, and values of keys such as
`password` and `token` become `[REDACTED]`.

**Error and panic messages are sent as they are.** Never put a secret or personal
data in one.

## Add your own context

Give the request or job its own hub. The global one is shared, so what you add to it ends
up in the events of other requests.

```go
hub := sentry.CurrentHub().Clone()
hub.Scope().SetContext("order", map[string]any{"id": order.ID, "items": len(order.Items)})
ctx := sentry.SetHubOnContext(c.Request.Context(), hub)
c.Request = c.Request.WithContext(ctx)
```

## Check it

Point `SENTRY_DSN` at a test project, add a route that panics, and call it. One event
must arrive, with your environment, your release, and the `request_id` of the
response's `X-Request-ID` header. Remove the route again.

## Remove it

`smokeforge remove error-tracking:sentry` needs a smokeforge newer than v0.3.13.
Older ones refuse, because they cannot take the dependency out again.
