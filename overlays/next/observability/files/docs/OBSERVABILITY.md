# Observability

This app's server emits three kinds of telemetry:

- **Logs** are JSON lines on stdout (the log baseline). A collector or the
  platform ships them; they are never exported over OTLP.
- **Traces** and **metrics** use OpenTelemetry and are pushed over OTLP/HTTP.
  There is no Prometheus `/metrics` endpoint and no second listener.

The code instruments against the OpenTelemetry API everywhere. The
`observability` feature adds `src/server/observability/`, which installs the SDK
and the OTLP/HTTP exporters at startup. Without it the API is a no-op: nothing
is recorded or exported. The browser is never traced, and no telemetry code is
sent to it.

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | empty | Collector base URL, for example `http://localhost:4318`. Export is off while it is empty. |
| `OTEL_SDK_DISABLED` | `false` | `true` turns telemetry off completely, for example to rule it out during an incident. |
| `OTEL_SERVICE_NAME` | `SERVICE_NAME` | The `service.name` of every span and metric. `SERVICE_NAME` defaults to the `package.json` name. |
| `OTEL_TRACES_SAMPLER` | `parentbased_traceidratio` | Follows the caller's sampling decision and samples new traces by ratio. Also accepted: `parentbased_always_on`, `parentbased_always_off`, `traceidratio`, `always_on`, `always_off`. |
| `OTEL_TRACES_SAMPLER_ARG` | `1.0` | The ratio, from 0 to 1. Keep 1.0 locally; about 0.1 suits busy production. |
| `OTEL_METRIC_EXPORT_INTERVAL` | `60000` | Milliseconds between metric exports. |
| `OTEL_BSP_SCHEDULE_DELAY` | `5000` | Milliseconds between span exports. |
| `OTEL_EXPORTER_OTLP_PROTOCOL` | `http/protobuf` | The only supported protocol. Startup fails on any other value. |

The exporters also read the standard `OTEL_EXPORTER_OTLP_HEADERS`,
`OTEL_EXPORTER_OTLP_TIMEOUT`, and per-signal `OTEL_EXPORTER_OTLP_TRACES_*` and
`OTEL_EXPORTER_OTLP_METRICS_*` settings. `OTEL_RESOURCE_ATTRIBUTES` adds
resource attributes. Put collector credentials in `OTEL_EXPORTER_OTLP_HEADERS`,
never in the endpoint URL. Keep them in your secret store, not in `.env.example`,
and never in a `NEXT_PUBLIC_*` variable.

Startup logs exactly one line about export:

- `telemetry export disabled`, with a `reason` naming the setting, when export
  is off. Nothing retries in the background.
- `telemetry export enabled`, with the service name and sampler, when it is on.

The startup line `server started` lists `observability` in `features`. A
failed export logs `telemetry export failed` at warn, once per failed batch. On
SIGTERM, after Next.js has finished the open requests, the process waits up to
5 seconds to flush pending spans and metrics.

## What is recorded

- **A server span per `withApi` request**, named `GET /api/v1/items/{id}`. It
  joins the trace of an incoming W3C `traceparent` and records
  `http.request.method`, `http.route`, `http.response.status_code`,
  `url.scheme`, `url.path`, `client.address`, and `network.protocol.version`. A
  5xx sets the span status to error and `error.type` to the status code. The
  query string, headers, and bodies are never recorded.
- **Log correlation.** Every log line written while a span is active carries
  `trace_id` and `span_id`, next to `request_id`.
- **`http.server.request.duration`**: a histogram in seconds, with the
  semantic-convention buckets, for `withApi` requests. Its attributes are
  `http.request.method`, `url.scheme`, `http.route`,
  `http.response.status_code`, `network.protocol.version`, and `error.type`
  on 5xx.
- **`http.server.active_requests`**: in-flight `withApi` requests, by method and
  scheme.
- **Event-loop metrics**, the saturation signal of a Node.js server:
  `nodejs.eventloop.delay.min`, `.max`, `.mean`, `.stddev`, `.p50`, `.p90`, and
  `.p99` in seconds, and `nodejs.eventloop.utilization` from 0 to 1. Each export
  covers the time since the previous one. The delay is the time between two
  10 ms timer ticks, so an idle server reports about 0.010, not 0.

Health and readiness probes are neither traced nor measured. A probe is a
route wrapped with `{ probe: true }` and listed in `src/lib/api/probes.ts`.

Rules and dashboards that query these through Prometheus see the default
OTLP name translation: dots become underscores and units become suffixes, so
`http.server.request.duration` becomes
`http_server_request_duration_seconds`.

## Spans Next.js emits

Once the SDK is installed, Next.js adds spans of its own around the ones above:
the request, the proxy, page renders, `generateMetadata`, and each server-side
`fetch`. They are how page renders and Route Handlers without `withApi` get
traced. Three things to know when you query them:

- **They use older attribute names**: `http.method`, `http.target`,
  `http.status_code`, and `http.url`, not `http.request.method`, `url.path`,
  `http.response.status_code`, and `url.full`. Their `http.route` keeps the
  folder spelling (`/api/v1/items/[id]`). Next.js controls these names; this
  app leaves them alone.
- **A `withApi` request has two spans of kind server**: the one Next.js emits,
  and below it the one described above. Count requests with
  `http.server.request.duration`, or filter spans on `http.request.method`,
  never by counting server spans.
- **Startup leaves a few one-span traces** named `load route module`: Next.js
  preloads its routes, outside any request.

`src/server/observability/next-spans.ts` changes only what must not be
exported: it drops probe requests and strips query strings from `http.target`,
`http.url`, and fetch span names. Next.js answers a request with an unknown HTTP
method itself, before `withApi` runs, so such a request appears only on a span
Next.js emits and in no metric.

This app has no rate limiter and no `JSON_UNKNOWN_FIELDS` setting, so the
`http.server.rate_limit.*` and `http.server.unknown_json_fields` counters of the
Go and Rust APIs have no counterpart here.

## One trace across web and API

A server-side `fetch` to the configured API carries `traceparent`, so the API's
server span joins the same trace. The configured API is `API_URL` (server only)
and `NEXT_PUBLIC_API_URL`; a base URL with a path covers only what is below that
path. Give both apps the same `OTEL_EXPORTER_OTLP_ENDPOINT`, and different
service names, to see the whole request in one place.

No other origin ever receives `traceparent`, `tracestate`, or `baggage`, also
not when the API redirects there: trace IDs are internal, and a third party
could use them to link requests. `src/server/observability/propagation.ts` hooks
Node's `fetch` directly, so there is no header to add by hand. It does not cover
`node:http` or `node:https` clients.

## Worked example: a custom span and a business metric

`src/app/api/v1/echo/route.ts` wraps its application call in a span and counts
calls by outcome. Create the tracer and instruments once, at module scope:

```ts
const tracer = trace.getTracer("app");
const echoCalls = metrics.getMeter("app").createCounter("app.echo.calls", {
  unit: "{call}",
  description: "Echo calls, by outcome (success or failure).",
});
```

Use them on every request. A span started with `startActiveSpan` becomes a child
of the active span, here the server span, and log lines written inside it carry
its `span_id`:

```ts
async function echo(message: string): Promise<string> {
  return tracer.startActiveSpan("echo", async (span) => {
    let outcome = "failure";

    try {
      const result = message; // Your application call goes here.
      outcome = "success";

      return result;
    } catch (error) {
      span.recordException(error instanceof Error ? error : String(error));
      span.setStatus({ code: SpanStatusCode.ERROR, message: "echo failed" });

      throw error;
    } finally {
      echoCalls.add(1, { outcome });
      span.end();
    }
  });
}
```

Always end the span in `finally`: a span that never ends is never exported.
Import only from `@opentelemetry/api`, never from the SDK: the code then works,
as a no-op, without the `observability` feature. Create instruments in Route
Handlers or modules they import, not in a module `src/instrumentation.ts` loads:
an instrument created before the SDK is installed records nothing.
`src/server/telemetry.test.ts` shows how to assert on spans and metrics with the
SDK's in-memory exporters.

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
- Bound anything a caller controls.
- High-cardinality detail belongs on spans or log lines, where it is cheap to
  store. A user ID may go on a span attribute if your privacy rules allow it.
  It never goes on a metric.
- Never record secrets or personal data in any attribute. The log redaction
  rules do not apply to spans.

## Local development

Run an OTLP backend and point the app at it, for example Grafana's all-in-one
`grafana/otel-lgtm` image. It is for development only; never ship it to
production. Its Grafana also listens on port 3000, so give it another one:

```bash
docker run --rm -p 3001:3000 -p 4318:4318 grafana/otel-lgtm
OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318 make dev
```

Open Grafana at http://localhost:3001 to explore traces and metrics.

## Production checklist

- Send telemetry to an OpenTelemetry Collector or a vendor's OTLP endpoint;
  put credentials in `OTEL_EXPORTER_OTLP_HEADERS`.
- Set `OTEL_TRACES_SAMPLER_ARG` to suit your traffic (about 0.1 for busy
  services). Callers' sampling decisions are always honoured, so an app that
  faces the internet directly lets clients force sampling: strip `traceparent`
  at the proxy if that matters.
- Using Prometheus? Enable its OTLP receiver (Prometheus 3), or run a collector
  in front of it; the app never exposes a scrape endpoint.
- Set retention for traces and metrics in the backend.
- Logs still leave through stdout: keep your log shipper.
- Export needs a long-running Node.js server. On a serverless platform the
  process may be frozen before it exports; use the platform's own integration.
