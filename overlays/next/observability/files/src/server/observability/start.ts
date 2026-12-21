import "server-only";
import { context, metrics, propagation, trace } from "@opentelemetry/api";
import { AsyncLocalStorageContextManager } from "@opentelemetry/context-async-hooks";
import {
  CompositePropagator,
  setGlobalErrorHandler,
  W3CBaggagePropagator,
  W3CTraceContextPropagator,
} from "@opentelemetry/core";
import { OTLPMetricExporter } from "@opentelemetry/exporter-metrics-otlp-proto";
import { OTLPTraceExporter } from "@opentelemetry/exporter-trace-otlp-proto";
import { detectResources, resourceAttributesEnvDetector, resourceFromAttributes } from "@opentelemetry/resources";
import { MeterProvider, PeriodicExportingMetricReader } from "@opentelemetry/sdk-metrics";
import {
  AlwaysOffSampler,
  AlwaysOnSampler,
  BatchSpanProcessor,
  ParentBasedSampler,
  type Sampler,
  TraceIdRatioBasedSampler,
  TracerProvider,
} from "@opentelemetry/sdk-trace";
import type { Logger } from "pino";
import { PROBE_ROUTES } from "@/lib/api/probes";
import { observeEventLoop } from "@/server/observability/event-loop";
import { ProbeFilter, QueryStringRemover } from "@/server/observability/next-spans";
import { propagateTraceTo } from "@/server/observability/propagation";
import type { TelemetrySettings } from "@/server/observability/settings";

// Stays under the 10 seconds Docker waits between SIGTERM and SIGKILL.
const FLUSH_TIMEOUT = 5_000;

// Installs the OpenTelemetry SDK behind the API the rest of the app uses, and
// pushes traces and metrics over OTLP/HTTP; logs stay on stdout. While export
// is off the API stays a no-op: one info line says why, and nothing retries in
// the background. The exporters read the other OTEL_EXPORTER_OTLP_* settings
// (headers, timeouts, per-signal endpoints) from the environment themselves.
// Returns a function that flushes and shuts the SDK down.
export function startTelemetry(settings: TelemetrySettings, logger: Logger): () => Promise<void> {
  if (settings.disabledReason) {
    logger.info({ reason: settings.disabledReason }, "telemetry export disabled");

    return async () => {};
  }

  // Export failures are reported once per failed batch, never with the payload.
  setGlobalErrorHandler((error) => {
    logger.warn({ error: message(error) }, "telemetry export failed");
  });

  const resource = detectResources({ detectors: [resourceAttributesEnvDetector] }).merge(
    resourceFromAttributes({
      "service.name": settings.serviceName,
      "service.version": settings.version,
      "deployment.environment.name": settings.environment,
    }),
  );
  const tracerProvider = new TracerProvider({
    resource,
    sampler: new ProbeFilter(buildSampler(settings), PROBE_ROUTES),
    spanProcessors: [
      new QueryStringRemover(),
      new BatchSpanProcessor({ exporter: new OTLPTraceExporter(), scheduledDelayMillis: settings.spanDelay }),
    ],
  });
  const meterProvider = new MeterProvider({
    resource,
    readers: [
      new PeriodicExportingMetricReader({
        exporter: new OTLPMetricExporter(),
        exportIntervalMillis: settings.metricInterval,
      }),
    ],
  });

  context.setGlobalContextManager(new AsyncLocalStorageContextManager());
  propagation.setGlobalPropagator(
    new CompositePropagator({ propagators: [new W3CTraceContextPropagator(), new W3CBaggagePropagator()] }),
  );
  trace.setGlobalTracerProvider(tracerProvider);
  metrics.setGlobalMeterProvider(meterProvider);

  observeEventLoop(meterProvider.getMeter("@/server/observability"));
  const stopPropagation = propagateTraceTo(settings.apiUrls);

  logger.info(
    { "service.name": settings.serviceName, sampler: settings.sampler, sampler_arg: settings.samplerArg },
    "telemetry export enabled",
  );

  const stop = async () => {
    stopPropagation();

    for (const result of await Promise.allSettled([tracerProvider.shutdown(), meterProvider.shutdown()])) {
      if (result.status === "rejected") {
        logger.warn({ error: message(result.reason) }, "telemetry shutdown failed");
      }
    }
  };
  flushBeforeExit(stop);

  return stop;
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

// On SIGTERM or SIGINT, Next.js finishes the open requests and then calls
// process.exit, which would drop what has not been exported yet, and it offers
// no hook in between. So once a signal arrives, the first process.exit waits
// for the flush, for at most FLUSH_TIMEOUT.
function flushBeforeExit(flush: () => Promise<void>): void {
  let armed = false;

  const arm = () => {
    if (armed) {
      return;
    }

    armed = true;
    const exit = process.exit;

    process.exit = ((code?: number) => {
      process.exit = exit;
      const timeout = new Promise((resolve) => setTimeout(resolve, FLUSH_TIMEOUT));
      void Promise.race([flush(), timeout]).finally(() => exit(code));
    }) as typeof process.exit;
  };

  process.on("SIGTERM", arm);
  process.on("SIGINT", arm);
}

export function buildSampler({ sampler, samplerArg }: Pick<TelemetrySettings, "sampler" | "samplerArg">): Sampler {
  switch (sampler) {
    case "always_on":
      return new AlwaysOnSampler();
    case "always_off":
      return new AlwaysOffSampler();
    case "traceidratio":
      return new TraceIdRatioBasedSampler(samplerArg);
    case "parentbased_always_on":
      return new ParentBasedSampler({ root: new AlwaysOnSampler() });
    case "parentbased_always_off":
      return new ParentBasedSampler({ root: new AlwaysOffSampler() });
    case "parentbased_traceidratio":
      return new ParentBasedSampler({ root: new TraceIdRatioBasedSampler(samplerArg) });
  }
}
