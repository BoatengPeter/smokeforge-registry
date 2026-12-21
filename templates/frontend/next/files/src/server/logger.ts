import "server-only";
import { isSpanContextValid, trace } from "@opentelemetry/api";
import pino, { type DestinationStream, type Logger } from "pino";
import { type LogSettings, loadLogSettings } from "@/server/log-settings";
import { redact } from "@/server/redact";
import { currentRequestId } from "@/server/request-context";

// The log baseline: one JSON object per line on stdout with time (RFC 3339,
// UTC), level, msg, service, env, and version, plus request_id inside a
// request and trace_id and span_id while a span is active.
// APP_ENV=development prints readable lines instead. Both formats are redacted
// at any depth (see src/server/redact.ts).
export function createLogger(
  settings: Pick<LogSettings, "env" | "level" | "service" | "version">,
  destination: DestinationStream = defaultDestination(settings),
): Logger {
  const instance = pino(
    {
      level: settings.level,
      base: {
        service: settings.service,
        env: settings.env,
        version: settings.version,
      },
      messageKey: "msg",
      timestamp: () => `,"time":"${new Date().toISOString()}"`,
      formatters: {
        level: (label) => ({ level: label }),
        bindings: (bindings) => redact(bindings),
        log: (object) => redact(object),
      },
      mixin: () => {
        const requestId = currentRequestId();
        const span = trace.getActiveSpan()?.spanContext();

        return {
          ...(requestId ? { request_id: requestId } : {}),
          ...(span && isSpanContextValid(span) ? { trace_id: span.traceId, span_id: span.spanId } : {}),
        };
      },
    },
    destination,
  );
  // pino skips the bindings formatter for child loggers, so their bindings
  // are redacted here. Children inherit this method from the root instance.
  const child = instance.child;
  instance.child = function (this: Logger, bindings, options) {
    return child.call(this, redact(bindings), options);
  } as Logger["child"];

  return instance;
}

function defaultDestination(settings: Pick<LogSettings, "env">): DestinationStream {
  if (settings.env === "development") {
    return { write: (line) => process.stdout.write(formatConsoleLine(line)) };
  }

  // Synchronous, so the shutdown line is written before the process exits.
  return pino.destination({ dest: 1, sync: true });
}

const BASELINE_FIELDS = ["level", "time", "msg", "service", "env", "version"];

// Renders one JSON line as "HH:MM:SS.mmm LEVEL msg key=value ...".
export function formatConsoleLine(line: string): string {
  const record = JSON.parse(line) as Record<string, unknown>;
  const fields = Object.entries(record)
    .filter(([key]) => !BASELINE_FIELDS.includes(key))
    .map(
      ([key, value]) =>
        `${key}=${typeof value === "string" ? value : JSON.stringify(value)}`,
    );
  const clock = String(record.time).slice(11, 23);
  const level = String(record.level).toUpperCase().padEnd(5);

  return `${[`${clock} ${level} ${String(record.msg ?? "")}`, ...fields].join(" ")}\n`;
}

export const logSettings = loadLogSettings();

export const logger = createLogger(logSettings);
