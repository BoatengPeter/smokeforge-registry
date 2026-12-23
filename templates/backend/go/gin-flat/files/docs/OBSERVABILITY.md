# Observability

This API emits three kinds of telemetry:

- **Logs** are JSON lines on stdout (the log baseline). A collector or the
  platform ships them; they are never exported over OTLP.
- **Traces** and **metrics** use OpenTelemetry and are pushed over OTLP/HTTP.
  There is no Prometheus `/metrics` endpoint and no second listener.

The code instruments against the OpenTelemetry API everywhere. The
`observability` feature adds the SDK and the OTLP/HTTP exporters to
`internal/telemetry`, which installs them at startup. Without the feature
everything below is a no-op: nothing is recorded or exported, and the settings
do nothing.

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | empty | Collector base URL, for example `http://localhost:4318`. Export is off while it is empty. |
| `OTEL_SDK_DISABLED` | `false` | `true` turns telemetry off completely, for example to rule it out during an incident. |
| `OTEL_SERVICE_NAME` | `SERVICE_NAME` | The `service.name` of every span and metric. `SERVICE_NAME` defaults to the project name. |
| `OTEL_TRACES_SAMPLER` | `parentbased_traceidratio` | Follows the caller's sampling decision and samples new traces by ratio. Also accepted: `parentbased_always_on`, `parentbased_always_off`, `traceidratio`, `always_on`, `always_off`. |
| `OTEL_TRACES_SAMPLER_ARG` | `1.0` | The ratio, from 0 to 1. Keep 1.0 locally; about 0.1 suits busy production. |
| `OTEL_METRIC_EXPORT_INTERVAL` | `60000` | Milliseconds between metric exports. |
| `OTEL_RESOURCE_ATTRIBUTES` | empty | More resource attributes for every span and metric, as `key=value,key=value` with percent-encoded values (`%2C` is a comma). A `service.instance.id` here replaces the default, a random UUID that each process generates when it starts; an empty one stays empty. Nothing else the app sets can be replaced: use the settings above for the service name, `APP_ENV` for the environment. A malformed entry is skipped with a warning that gives its position. |
| `OTEL_EXPORTER_OTLP_PROTOCOL` | `http/protobuf` | The only supported protocol. Startup fails on any other value. |

`go.mod` lists `otel/sdk` and `otel/sdk/metric` even without the feature: the
project's own tests record spans and metrics with them. The API binary uses the SDK
only with the feature.

The exporters also read the standard `OTEL_EXPORTER_OTLP_HEADERS`,
`OTEL_EXPORTER_OTLP_TIMEOUT`, and per-signal `OTEL_EXPORTER_OTLP_TRACES_*` and
`OTEL_EXPORTER_OTLP_METRICS_*` settings. Put collector credentials in
`OTEL_EXPORTER_OTLP_HEADERS`, never in the endpoint URL.
Keep them in your secret store, not in `.env.example`.

Startup logs exactly one line about export:

- `telemetry export disabled`, with a `reason` naming the setting, when export
  is off. Nothing retries in the background.
- `telemetry export enabled`, with the service name and sampler, when it is on.

The startup line `server started` lists `observability` in `features`. A
failed export logs `telemetry export failed` at warn, once per failed batch.
Shutdown flushes pending spans and metrics within `SHUTDOWN_TIMEOUT`.

## What is recorded

- **A server span per request**, named `GET /api/v1/items/{id}`. It continues an
  incoming W3C `traceparent` and records `http.request.method`, `http.route`,
  `http.response.status_code`, `url.scheme`, `url.path`, `client.address`, and
  `network.protocol.version`. A 5xx sets the span status to error and
  `error.type` to the status code. The query string, headers, and bodies are
  never recorded. Health and readiness probes are not traced.
- **Log correlation.** Every log line written during a request carries
  `trace_id` and `span_id`, next to `request_id`.
- **`http.server.request.duration`**: a histogram in seconds, with the
  semantic-convention buckets. Its attributes are `http.request.method`,
  `url.scheme`, `http.route` (absent for unmatched requests),
  `http.response.status_code`, `network.protocol.version`, and `error.type`
  on 5xx. Unknown methods are recorded as `_OTHER`.
- **`http.server.active_requests`**: in-flight requests, by method and scheme.
- **Go runtime metrics** from the OpenTelemetry runtime instrumentation:
  `go.memory.used`, `go.memory.limit`, `go.memory.allocated`,
  `go.memory.allocations`, `go.memory.gc.goal`, `go.goroutine.count`,
  `go.processor.limit`, and `go.config.gogc`.
- **Hardening counters**, with the same names and attributes in every stack:
  - `http.server.rate_limit.decisions`: `policy` (`anonymous`, `user`, `write`,
    `login`) and `outcome` (`allowed`, `limited`);
  - `http.server.rate_limit.store_errors`: `policy`. Each one is a request let
    through because the limiter store failed;
  - `http.server.unknown_json_fields`: `outcome` (`logged` or `rejected`).
    Keep `JSON_UNKNOWN_FIELDS=log` until the logged count stays at zero, then
    switch to `reject`.

## Dependencies

Each call to a dependency during a request is a **client span**, a child of the
request's server span (or of the job's span). The features that talk to a
dependency add their section below. The rules are the same for all of them:

- Names and attributes follow the OpenTelemetry semantic conventions.
- Values never leave the process: no query parameters, cache keys, search terms,
  object keys, message bodies, or query strings.
- A failed call sets the span status to error, without a message, and
  `error.type` to the dependency's own code, or `timeout`, `canceled`, or
  `_OTHER`.
- Work outside a request or job (startup checks, readiness probes, lease
  renewals) has no span. Each one would be a trace of its own.

<!-- smokeforge:anchor observability-dependencies -->

## Prometheus names

Rules and dashboards that query these through Prometheus see the default
OTLP name translation: dots become underscores and units become suffixes, so
`http.server.request.duration` becomes
`http_server_request_duration_seconds`.

## Worked example: a custom span and a business metric

The ping handler in `internal/httpapi/handler.go` wraps its application call
in a span and counts calls by outcome. Create instruments once, when the
handler is built:

```go
tracer:    providers.tracerProvider.Tracer(instrumentationScope),
pingCalls: int64Counter(providers.meter(), "app.ping.calls", "{call}", "Ping calls, by outcome (success or failure)."),
```

Use them on every request, with the request's context so the span becomes a
child of the server span:

```go
func (h *handler) ping(ctx context.Context) (string, error) {
	ctx, span := h.tracer.Start(ctx, "ping")
	defer span.End()

	message, err := h.pinger.Ping(ctx)

	outcome := "success"
	if err != nil {
		outcome = "failure"

		span.RecordError(err)
		span.SetStatus(codes.Error, "ping failed")
	}

	h.pingCalls.Add(ctx, 1, metric.WithAttributes(attribute.String("outcome", outcome)))

	return message, err
}
```

For a call to a dependency of your own, start the span with
`telemetry.StartClient` and mark a failure with `telemetry.Fail`.

Outside the HTTP package, take a `trace.Tracer` and a `metric.Meter` from
`otel.Tracer` and `otel.Meter` with your package's import path as the name.
Depend only on `go.opentelemetry.io/otel`, never on the SDK: the code then
works, as a no-op, without the `observability` feature.
`TestTelemetryPingExample` in `internal/httpapi/telemetry_test.go` shows how
to assert on spans and metrics with the SDK's in-memory recorders.

## Naming

- Use semantic-convention names when one exists (`http.*`, `db.*`,
  `messaging.*`). Check the OpenTelemetry semantic conventions before you invent
  one.
- Name your own metrics `app.<area>.<thing>` in lowercase dotted style, with
  a plural noun for counters (`app.orders.created`) and the unit in `unit`,
  never in the name. Durations are histograms in seconds (`s`).
- Name spans after the operation, not the data: `orders.create`, not
  `create order 42`.
- Attribute keys are dotted and lowercase. Reuse semantic-convention keys
  (`http.route`, `error.type`) before inventing your own.

## Keep attributes low-cardinality

Every distinct combination of metric attributes is a new time series that the
backend stores and bills. One unbounded attribute can multiply a metric into
millions of series.

- **Never** put IDs, emails, raw paths, query strings, request IDs, trace IDs,
  timestamps, or free text in metric attributes. Use the route pattern
  (`/items/{id}`), not the path.
- **Do** use small fixed sets: an outcome, a policy name, a status code, a
  method, a queue name.
- Bound anything a caller controls. The middleware maps unknown HTTP methods to
  `_OTHER` for this reason.
- High-cardinality detail belongs on spans or log lines, where it is cheap to
  store. A user ID may go on a span attribute if your privacy rules allow it.
  It never goes on a metric.
- Never record secrets or personal data in any attribute. The log redaction
  rules do not apply to spans.

## Local development

Any OTLP backend works. Without Docker Compose, start Grafana's all-in-one image
with one command, and point the API at it:

```bash
docker run -d --rm -p 127.0.0.1:3001:3000 -p 127.0.0.1:4318:4318 grafana/otel-lgtm:0.44.0
OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318 make run
```

Open Grafana at http://localhost:3001 to explore traces and metrics. The image is
**for development only**: its Grafana needs no login, so publish its ports on
`127.0.0.1` and never ship it to production.

<!-- smokeforge:anchor observability-local-stack -->

## Production checklist

- **Never run `grafana/otel-lgtm` in production.** It is a development image: one
  container, no login, nothing replicated.
- **Collector.** Send telemetry to an OpenTelemetry Collector next to the app, or
  to a vendor's OTLP endpoint. A collector batches, retries, and keeps backend
  credentials out of the app. Give it a `memory_limiter`, use TLS when traffic
  leaves the host, and keep its ports private. Without one, put the credentials
  in `OTEL_EXPORTER_OTLP_HEADERS`.
- **Sampling.** Set `OTEL_TRACES_SAMPLER_ARG` to suit your traffic (about 0.1 for
  busy services). Metrics are never sampled, so rates and alerts stay exact.
  Callers' sampling decisions are always honoured, so an app that faces the
  internet directly lets clients force sampling: strip `traceparent` at the proxy
  if that matters. To keep every failed or slow trace, sample in the collector
  (`tail_sampling`) and leave the app at 1.0.
- **Prometheus.** The API never exposes a scrape endpoint. Start Prometheus 3
  with `--web.enable-otlp-receiver` and have the collector push to
  `/api/v1/otlp`. The receiver has no login: keep it private. Keep the default
  name translation (`UnderscoreEscapingWithSuffixes`), which the shipped rules and
  dashboards expect, and set `storage.tsdb.out_of_order_time_window` (for example
  `10m`) so that late batches are kept.
- **Several instances.** Every process names itself with its own
  `service.instance.id`, the `instance` label in Prometheus, so the metrics of
  replicas do not overwrite each other. The default is random, so each restart
  starts new series. To use a name you recognise, set
  `OTEL_RESOURCE_ATTRIBUTES=service.instance.id=<pod name>`. Keep it unique: an
  API and a worker with the same service name need different values too.
- **Retention.** Keep metrics longer than the 30-day SLO window; Prometheus keeps
  15 days by default (`--storage.tsdb.retention.time`). Traces are larger and
  rarely read after a week or two.
- **Alerts.** Load the rules in `deploy/observability/rules` (from the
  `observability` feature) into Prometheus, and route them with Alertmanager:
  `page` and `critical` to whoever is on call, `ticket` and `warning` to a queue.
  Test the route with a real alert.
- **Logs** still leave through stdout: keep your log shipper.
