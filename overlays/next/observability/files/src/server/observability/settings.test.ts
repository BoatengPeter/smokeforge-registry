/** @jest-environment node */

import { loadTelemetrySettings } from "@/server/observability/settings";

const ENDPOINT = "http://localhost:4318";

describe("telemetry settings", () => {
  it("reads blank values as not set, as .env.example lists them", () => {
    const settings = loadTelemetrySettings({
      SERVICE_NAME: "shop",
      APP_ENV: "staging",
      OTEL_EXPORTER_OTLP_ENDPOINT: "",
      OTEL_SERVICE_NAME: "",
      OTEL_TRACES_SAMPLER: "",
      OTEL_TRACES_SAMPLER_ARG: "",
    });

    expect(settings).toEqual({
      disabledReason: "OTEL_EXPORTER_OTLP_ENDPOINT is not set",
      serviceName: "shop",
      version: "0.1.0",
      environment: "staging",
      sampler: "parentbased_traceidratio",
      samplerArg: 1,
      metricInterval: 60_000,
      spanDelay: 5_000,
      apiUrls: [],
    });
  });

  it("exports once an endpoint is set, unless the SDK is disabled", () => {
    expect(loadTelemetrySettings({ OTEL_EXPORTER_OTLP_ENDPOINT: ENDPOINT }).disabledReason).toBeUndefined();
    expect(
      loadTelemetrySettings({ OTEL_EXPORTER_OTLP_ENDPOINT: ENDPOINT, OTEL_SDK_DISABLED: "TRUE" }).disabledReason,
    ).toBe("OTEL_SDK_DISABLED is true");
  });

  it("prefers OTEL_SERVICE_NAME over SERVICE_NAME", () => {
    expect(loadTelemetrySettings({ SERVICE_NAME: "shop", OTEL_SERVICE_NAME: "shop-web" }).serviceName).toBe("shop-web");
  });

  it("propagates only to the configured API", () => {
    expect(loadTelemetrySettings({ API_URL: "http://api:8080" }).apiUrls).toEqual(["http://api:8080"]);
  });

  it.each([
    ["OTEL_EXPORTER_OTLP_ENDPOINT", "localhost:4318"],
    ["OTEL_EXPORTER_OTLP_PROTOCOL", "grpc"],
    ["OTEL_SDK_DISABLED", "maybe"],
    ["OTEL_TRACES_SAMPLER", "jaeger_remote"],
    ["OTEL_TRACES_SAMPLER_ARG", "1.5"],
    ["OTEL_TRACES_SAMPLER_ARG", "-0.1"],
    ["OTEL_METRIC_EXPORT_INTERVAL", "0"],
    ["API_URL", "api:8080"],
  ])("rejects %s=%s by name", (key, value) => {
    expect(() => loadTelemetrySettings({ [key]: value })).toThrow(key);
  });
});
