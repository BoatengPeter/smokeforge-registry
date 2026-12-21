/** @jest-environment node */

import { ROOT_CONTEXT, trace } from "@opentelemetry/api";
import {
  AlwaysOnSampler,
  InMemorySpanExporter,
  SimpleSpanProcessor,
  TracerProvider,
} from "@opentelemetry/sdk-trace";
import { ProbeFilter, QueryStringRemover } from "@/server/observability/next-spans";

const exporter = new InMemorySpanExporter();
const tracer = new TracerProvider({
  sampler: new ProbeFilter(new AlwaysOnSampler(), ["/api/health"]),
  spanProcessors: [new QueryStringRemover(), new SimpleSpanProcessor({ exporter })],
}).getTracer("next.js");

function request(target: string, parent = ROOT_CONTEXT) {
  const root = tracer.startSpan("GET", { attributes: { "http.method": "GET", "http.target": target } }, parent);
  tracer.startSpan("executing api route", {}, trace.setSpan(parent, root)).end();
  root.end();
}

beforeEach(() => exporter.reset());

describe("spans Next.js emits", () => {
  it.each(["/api/health", "/api/health/", "/api/health?verbose=1"])("drops the whole request to the probe %s", (target) => {
    request(target);

    expect(exporter.getFinishedSpans()).toHaveLength(0);
  });

  it("drops a probe that arrives with a sampled traceparent", () => {
    const caller = { traceId: "4bf92f3577b34da6a3ce929d0e0e4736", spanId: "00f067aa0ba902b7", traceFlags: 1, isRemote: true };
    request("/api/health", trace.setSpanContext(ROOT_CONTEXT, caller));

    expect(exporter.getFinishedSpans()).toHaveLength(0);
  });

  it("keeps every other request", () => {
    request("/api/healthy");

    expect(exporter.getFinishedSpans()).toHaveLength(2);
  });

  it("exports no query string", () => {
    request("/reset-password?token=planted");
    tracer
      .startSpan("fetch GET https://api.example.com/v1/items?key=planted", {
        attributes: { "http.url": "https://api.example.com/v1/items?key=planted" },
      })
      .end();

    const spans = exporter.getFinishedSpans().map(({ name, attributes }) => ({ name, attributes }));
    expect(JSON.stringify(spans)).not.toContain("planted");
    expect(spans).toContainEqual({
      name: "fetch GET https://api.example.com/v1/items",
      attributes: { "http.url": "https://api.example.com/v1/items" },
    });
  });
});
