import "server-only";
import { type Attributes, metrics, SpanKind, SpanStatusCode, trace } from "@opentelemetry/api";
import { clientAddress, peerProtocol } from "@/server/client-address";

// Instruments against the OpenTelemetry API only. Without the observability
// feature nothing implements that API: nothing is recorded or exported, and an
// incoming traceparent is ignored. See "Telemetry" in CONTEXT.md.
const SCOPE = "@/server/telemetry";

// The semantic-convention buckets of http.server.request.duration, in seconds.
const DURATION_BUCKETS = [0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1, 2.5, 5, 7.5, 10];

// Any other method is recorded as _OTHER, so a caller cannot grow the number of
// metric series.
const KNOWN_METHODS = new Set(["CONNECT", "DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT", "TRACE"]);

// Created once, when a Route Handler loads: Next.js does that after the SDK is
// installed. An instrument created before that would record nothing.
const tracer = trace.getTracer(SCOPE);
const meter = metrics.getMeter(SCOPE);
const requestDuration = meter.createHistogram("http.server.request.duration", {
  unit: "s",
  description: "Duration of HTTP server requests.",
  advice: { explicitBucketBoundaries: DURATION_BUCKETS },
});
const activeRequests = meter.createUpDownCounter("http.server.active_requests", {
  unit: "{request}",
  description: "Number of active HTTP server requests.",
});

// Serves one Route Handler request inside a server span and records
// http.server.request.duration and http.server.active_requests. Names and
// attributes are the ones the Go and Rust APIs use. `route` is the pattern in
// the {name} form. The span joins the trace of the incoming traceparent, which
// Next.js has already made active. The query string, headers, and bodies are
// never recorded.
export async function traceRequest(
  request: Request,
  route: string,
  trustedProxies: string[],
  serve: () => Promise<Response>,
): Promise<Response> {
  const known = KNOWN_METHODS.has(request.method);
  const method = known ? request.method : "_OTHER";
  const { scheme, version } = peerProtocol(request.headers);
  const shared: Attributes = { "http.request.method": method, "url.scheme": scheme };
  const measured: Attributes = {
    ...shared,
    "http.route": route,
    ...(version ? { "network.protocol.version": version } : {}),
  };
  const address = clientAddress(request.headers, trustedProxies);
  const started = performance.now();

  activeRequests.add(1, shared);

  return tracer.startActiveSpan(
    `${known ? method : "HTTP"} ${route}`,
    {
      kind: SpanKind.SERVER,
      attributes: {
        ...measured,
        "url.path": new URL(request.url).pathname,
        ...(address ? { "client.address": address } : {}),
        ...(known ? {} : { "http.request.method_original": request.method }),
      },
    },
    async (span) => {
      let status = 500;

      try {
        const response = await serve();
        status = response.status;

        return response;
      } finally {
        const outcome: Attributes = {
          "http.response.status_code": status,
          ...(status >= 500 ? { "error.type": String(status) } : {}),
        };

        if (status >= 500) {
          span.setStatus({ code: SpanStatusCode.ERROR });
        }

        span.setAttributes(outcome);
        // Recorded before the span ends, so an exemplar can point to it.
        requestDuration.record((performance.now() - started) / 1000, { ...measured, ...outcome });
        activeRequests.add(-1, shared);
        span.end();
      }
    },
  );
}
