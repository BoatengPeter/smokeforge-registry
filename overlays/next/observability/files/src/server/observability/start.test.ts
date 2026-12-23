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

    expect(buildResource(settings, capture().logger).attributes).toEqual({
      "telemetry.sdk.language": "nodejs",
      "telemetry.sdk.name": "opentelemetry",
      "telemetry.sdk.version": expect.any(String),
      "service.name": "shop-web",
      "service.version": "1.0.0",
      "deployment.environment.name": "staging",
      "service.instance.id": expect.stringMatching(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/),
    });
  });

  it.each(["replica-7", ""])("takes the instance ID %j from OTEL_RESOURCE_ATTRIBUTES", (id) => {
    process.env.OTEL_RESOURCE_ATTRIBUTES = `service.instance.id=${id}`;

    expect(buildResource(settings, capture().logger).attributes["service.instance.id"]).toBe(id);
  });

  it("lets OTEL_RESOURCE_ATTRIBUTES add attributes but not replace the app's own", () => {
    process.env.OTEL_RESOURCE_ATTRIBUTES =
      "service.name=x,service.version=x,deployment.environment.name=x,telemetry.sdk.name=x,oops,team=core";
    const { lines, logger } = capture();

    expect(buildResource(settings, logger).attributes).toMatchObject({
      "service.name": "shop-web",
      "service.version": "1.0.0",
      "deployment.environment.name": "staging",
      "telemetry.sdk.name": "opentelemetry",
      team: "core",
    });
    expect(lines).toEqual([expect.objectContaining({ level: "warn", position: 5 })]);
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
