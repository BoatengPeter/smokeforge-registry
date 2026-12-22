/** @jest-environment node */

import { trace } from "@opentelemetry/api";
import { createLogger } from "@/server/logger";
import { loadTelemetrySettings } from "@/server/observability/settings";
import { buildResource, buildSampler, startTelemetry } from "@/server/observability/start";

function capture() {
  const lines: Record<string, unknown>[] = [];
  const logger = createLogger(
    { env: "staging", level: "info", service: "web", version: "1.0.0" },
    { write: (line: string) => lines.push(JSON.parse(line)) },
  );

  return { lines, logger };
}

// Runs first: the global providers can be set only once.
describe("without export", () => {
  it.each([
    [{}, "OTEL_EXPORTER_OTLP_ENDPOINT is not set"],
    [
      { OTEL_EXPORTER_OTLP_ENDPOINT: "http://127.0.0.1:1", OTEL_SDK_DISABLED: "true" },
      "OTEL_SDK_DISABLED is true",
    ],
  ])("stays a no-op with one line that says why: %j", async (source, reason) => {
    const { lines, logger } = capture();

    await startTelemetry(loadTelemetrySettings(source), logger)();

    expect(lines).toEqual([expect.objectContaining({ level: "info", msg: "telemetry export disabled", reason })]);
    expect(trace.getTracer("test").startSpan("work").isRecording()).toBe(false);
  });
});

describe("resource", () => {
  const settings = { serviceName: "shop-web", version: "1.0.0", environment: "staging" };
  const original = process.env.OTEL_RESOURCE_ATTRIBUTES;

  afterEach(() => {
    if (original === undefined) {
      delete process.env.OTEL_RESOURCE_ATTRIBUTES;
    } else {
      process.env.OTEL_RESOURCE_ATTRIBUTES = original;
    }
  });

  it("names the process with a random UUID", () => {
    delete process.env.OTEL_RESOURCE_ATTRIBUTES;

    expect(buildResource(settings).attributes).toEqual({
      "service.name": "shop-web",
      "service.version": "1.0.0",
      "deployment.environment.name": "staging",
      "service.instance.id": expect.stringMatching(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/),
    });
  });

  it("takes the instance ID from OTEL_RESOURCE_ATTRIBUTES", () => {
    process.env.OTEL_RESOURCE_ATTRIBUTES = "service.instance.id=replica-7";

    expect(buildResource(settings).attributes["service.instance.id"]).toBe("replica-7");
  });
});

describe("sampler", () => {
  it.each([
    ["parentbased_traceidratio", "ParentBased{root=TraceIdRatioBased{0.25}"],
    ["parentbased_always_off", "ParentBased{root=AlwaysOffSampler"],
    ["traceidratio", "TraceIdRatioBased{0.25}"],
    ["always_on", "AlwaysOnSampler"],
  ] as const)("builds %s", (sampler, description) => {
    expect(buildSampler({ sampler, samplerArg: 0.25 }).toString()).toContain(description);
  });
});

// The exporters load node:http on first use, which Jest cannot do, so this
// checks everything up to the network.
describe("with an endpoint", () => {
  it("installs the SDK and says so in one line", () => {
    const { lines, logger } = capture();
    const settings = loadTelemetrySettings({
      OTEL_EXPORTER_OTLP_ENDPOINT: "http://127.0.0.1:1",
      OTEL_SERVICE_NAME: "shop-web",
      OTEL_TRACES_SAMPLER_ARG: "1",
    });

    startTelemetry(settings, logger);

    expect(trace.getTracer("test").startSpan("work").isRecording()).toBe(true);
    expect(lines).toEqual([
      expect.objectContaining({
        level: "info",
        msg: "telemetry export enabled",
        "service.name": "shop-web",
        sampler: "parentbased_traceidratio",
        sampler_arg: 1,
      }),
    ]);
  });
});
