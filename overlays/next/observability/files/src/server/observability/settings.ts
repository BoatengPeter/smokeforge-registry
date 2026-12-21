import { z } from "zod";
import { env } from "@/lib/env";
import { loadLogSettings } from "@/server/log-settings";

export const SAMPLERS = [
  "parentbased_traceidratio",
  "parentbased_always_on",
  "parentbased_always_off",
  "traceidratio",
  "always_on",
  "always_off",
] as const;

// .env.example lists some settings without a value, which means "not set".
function setting<T extends z.ZodType>(schema: T) {
  return z.preprocess((value) => (typeof value === "string" && value.trim() === "" ? undefined : value), schema);
}

const httpUrl = z.url({ protocol: /^https?$/, message: "must be an http or https URL" });

// Settings the exporters would misread stop the server at startup. An empty
// endpoint is valid: export is off until one is set.
const telemetrySettingsSchema = z.object({
  OTEL_SDK_DISABLED: setting(z.stringbool({ truthy: ["true"], falsy: ["false"] }).default(false)),
  OTEL_EXPORTER_OTLP_ENDPOINT: setting(httpUrl.optional()),
  OTEL_EXPORTER_OTLP_PROTOCOL: setting(
    z.literal("http/protobuf", { message: "must be http/protobuf" }).default("http/protobuf"),
  ),
  OTEL_SERVICE_NAME: setting(z.string().trim().optional()),
  OTEL_TRACES_SAMPLER: setting(z.enum(SAMPLERS).default("parentbased_traceidratio")),
  OTEL_TRACES_SAMPLER_ARG: setting(z.coerce.number().min(0).max(1).default(1)),
  OTEL_METRIC_EXPORT_INTERVAL: setting(z.coerce.number().int().positive().default(60_000)),
  OTEL_BSP_SCHEDULE_DELAY: setting(z.coerce.number().int().positive().default(5_000)),
  API_URL: setting(httpUrl.optional()),
});

export type TelemetrySettings = {
  // Why nothing is exported, naming the setting; undefined when export is on.
  disabledReason?: string;
  serviceName: string;
  version: string;
  environment: string;
  sampler: (typeof SAMPLERS)[number];
  samplerArg: number;
  // Milliseconds. The SDK does not read these two from the environment.
  metricInterval: number;
  spanDelay: number;
  // The only base URLs that may receive traceparent.
  apiUrls: string[];
};

type Environment = Record<string, string | undefined>;

export function loadTelemetrySettings(source: Environment = process.env): TelemetrySettings {
  const parsed = telemetrySettingsSchema.safeParse(
    Object.fromEntries(Object.keys(telemetrySettingsSchema.shape).map((key) => [key, source[key]])),
  );

  if (!parsed.success) {
    const problems = parsed.error.issues.map((issue) => `${issue.path.join(".")}: ${issue.message}`).join("; ");

    throw new Error(`Invalid telemetry configuration: ${problems}`);
  }

  const { service, version, env: environment } = loadLogSettings(source);
  const settings = parsed.data;

  return {
    disabledReason: disabledReason(settings),
    serviceName: settings.OTEL_SERVICE_NAME ?? service,
    version,
    environment,
    sampler: settings.OTEL_TRACES_SAMPLER,
    samplerArg: settings.OTEL_TRACES_SAMPLER_ARG,
    metricInterval: settings.OTEL_METRIC_EXPORT_INTERVAL,
    spanDelay: settings.OTEL_BSP_SCHEDULE_DELAY,
    apiUrls: [settings.API_URL, env.NEXT_PUBLIC_API_URL].filter((url) => url !== undefined),
  };
}

function disabledReason(settings: z.infer<typeof telemetrySettingsSchema>): string | undefined {
  if (settings.OTEL_SDK_DISABLED) {
    return "OTEL_SDK_DISABLED is true";
  }

  return settings.OTEL_EXPORTER_OTLP_ENDPOINT ? undefined : "OTEL_EXPORTER_OTLP_ENDPOINT is not set";
}
