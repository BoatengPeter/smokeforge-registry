/** @jest-environment node */

import { context, metrics, type Context, SpanKind, SpanStatusCode, trace } from "@opentelemetry/api";
import { AsyncLocalStorageContextManager } from "@opentelemetry/context-async-hooks";
import {
  AggregationTemporality,
  InMemoryMetricExporter,
  MeterProvider,
  PeriodicExportingMetricReader,
} from "@opentelemetry/sdk-metrics";
import { InMemorySpanExporter, SimpleSpanProcessor, TracerProvider } from "@opentelemetry/sdk-trace";
import type { ApiHandler } from "@/lib/api/handler";

const mockLines: Record<string, unknown>[] = [];

jest.mock("@/server/logger", () => {
  const actual = jest.requireActual("@/server/logger");
  const settings = { env: "staging", level: "debug", service: "web", version: "1.0.0" };

  return {
    ...actual,
    logSettings: { ...settings, logRequests: true, trustedProxies: [] },
    logger: actual.createLogger(settings, { write: (line: string) => mockLines.push(JSON.parse(line)) }),
  };
});

const TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736";
const PARENT_SPAN_ID = "00f067aa0ba902b7";

const spans = new InMemorySpanExporter();
const points = new InMemoryMetricExporter(AggregationTemporality.CUMULATIVE);
const meterProvider = new MeterProvider({ readers: [new PeriodicExportingMetricReader({ exporter: points })] });

// Next.js extracts traceparent and runs a Route Handler inside that context.
const incoming: Context = trace.setSpanContext(context.active(), {
  traceId: TRACE_ID,
  spanId: PARENT_SPAN_ID,
  traceFlags: 1,
  isRemote: true,
});

// Next.js loads Route Handlers after src/instrumentation.ts has installed the
// SDK, and so does this test.
let withApi: typeof import("@/lib/api/handler").withApi;

beforeAll(async () => {
  context.setGlobalContextManager(new AsyncLocalStorageContextManager());
  trace.setGlobalTracerProvider(new TracerProvider({ spanProcessors: [new SimpleSpanProcessor({ exporter: spans })] }));
  metrics.setGlobalMeterProvider(meterProvider);
  ({ withApi } = await import("@/lib/api/handler"));
});

afterAll(() => meterProvider.shutdown());

function serve(handler: ApiHandler, method = "GET") {
  const request = new Request("http://localhost/api/items/4f1c9a?token=planted", { method });

  return context.with(incoming, async () => handler(request));
}

async function metricPoints(name: string) {
  points.reset();
  await meterProvider.forceFlush();

  return points
    .getMetrics()
    .flatMap((resource) => resource.scopeMetrics.flatMap((scope) => scope.metrics))
    .filter((metric) => metric.descriptor.name === name)
    .flatMap((metric) => metric.dataPoints.map((point) => ({ ...point, unit: metric.descriptor.unit })));
}

beforeEach(() => {
  mockLines.length = 0;
  spans.reset();
});

describe("withApi with an OpenTelemetry SDK", () => {
  it("continues the incoming trace in a server span named after the route", async () => {
    await serve(withApi("/api/items/[id]", () => new Response(null, { status: 204 })));

    const [span] = spans.getFinishedSpans();
    expect(span.name).toBe("GET /api/items/{id}");
    expect(span.kind).toBe(SpanKind.SERVER);
    expect(span.spanContext().traceId).toBe(TRACE_ID);
    expect(span.parentSpanContext?.spanId).toBe(PARENT_SPAN_ID);
    expect(span.attributes).toMatchObject({
      "http.request.method": "GET",
      "http.route": "/api/items/{id}",
      "http.response.status_code": 204,
      "url.scheme": "http",
      "url.path": "/api/items/4f1c9a",
    });
    expect(JSON.stringify(span.attributes)).not.toContain("planted");
  });

  it("puts the span on every log line of the request", async () => {
    await serve(
      withApi("/api/items/[id]", () => {
        throw new Error("boom");
      }),
    );

    const [span] = spans.getFinishedSpans();
    expect(mockLines.map((line) => line.msg)).toEqual(["panic recovered", "http request"]);

    for (const line of mockLines) {
      expect(line).toMatchObject({ trace_id: TRACE_ID, span_id: span.spanContext().spanId });
    }
  });

  it("marks a 5xx as an error, and a 4xx not", async () => {
    await serve(withApi("/api/items/[id]", () => new Response(null, { status: 503 })));
    await serve(withApi("/api/items/[id]", () => new Response(null, { status: 404 })));

    const [failed, missing] = spans.getFinishedSpans();
    expect(failed.status.code).toBe(SpanStatusCode.ERROR);
    expect(failed.attributes["error.type"]).toBe("503");
    expect(missing.status.code).toBe(SpanStatusCode.UNSET);
    expect(missing.attributes).not.toHaveProperty("error.type");
  });

  it("records an unknown method as _OTHER, keeping the original on the span only", async () => {
    await serve(withApi("/api/unknown-method", () => new Response(null, { status: 204 })), "PURGE");

    const [span] = spans.getFinishedSpans();
    expect(span.name).toBe("HTTP /api/unknown-method");
    expect(span.attributes).toMatchObject({
      "http.request.method": "_OTHER",
      "http.request.method_original": "PURGE",
    });

    const recorded = await metricPoints("http.server.request.duration");
    expect(recorded.map((point) => point.attributes)).toContainEqual(
      expect.objectContaining({ "http.request.method": "_OTHER", "http.route": "/api/unknown-method" }),
    );
    expect(JSON.stringify(recorded)).not.toContain("PURGE");
  });

  it("measures the duration in seconds with the semantic-convention buckets", async () => {
    await serve(withApi("/api/measured", () => new Response(null, { status: 200 })));

    const point = (await metricPoints("http.server.request.duration")).find(
      ({ attributes }) => attributes["http.route"] === "/api/measured",
    );
    expect(point?.unit).toBe("s");
    expect(point?.attributes).toEqual({
      "http.request.method": "GET",
      "url.scheme": "http",
      "http.route": "/api/measured",
      "http.response.status_code": 200,
    });
    expect(point?.value).toMatchObject({
      count: 1,
      buckets: { boundaries: [0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.25, 0.5, 0.75, 1, 2.5, 5, 7.5, 10] },
    });
  });

  it("counts requests in flight", async () => {
    let during: Awaited<ReturnType<typeof metricPoints>> = [];
    await serve(
      withApi("/api/items/[id]", async () => {
        during = await metricPoints("http.server.active_requests");
        return new Response(null, { status: 204 });
      }),
    );

    expect(during).toContainEqual(
      expect.objectContaining({ value: 1, attributes: { "http.request.method": "GET", "url.scheme": "http" } }),
    );
    const after = await metricPoints("http.server.active_requests");
    expect(after.every((point) => point.value === 0)).toBe(true);
  });

  it("shows a custom span and a business metric in the echo route", async () => {
    const { POST } = await import("@/app/api/v1/echo/route");
    const body = JSON.stringify({ message: "hello" });
    await context.with(incoming, async () => POST(new Request("http://localhost/api/v1/echo", { method: "POST", body })));

    const [echo, server] = spans.getFinishedSpans();
    expect(echo.name).toBe("echo");
    expect(echo.parentSpanContext?.spanId).toBe(server.spanContext().spanId);
    expect(await metricPoints("app.echo.calls")).toEqual([
      expect.objectContaining({ value: 1, attributes: { outcome: "success" } }),
    ]);
  });

  it("neither traces nor measures probes", async () => {
    await serve(withApi("/api/probe", () => new Response(null, { status: 200 }), { probe: true }));

    expect(spans.getFinishedSpans()).toHaveLength(0);
    const recorded = await metricPoints("http.server.request.duration");
    expect(recorded.map((point) => point.attributes["http.route"])).not.toContain("/api/probe");
  });
});
