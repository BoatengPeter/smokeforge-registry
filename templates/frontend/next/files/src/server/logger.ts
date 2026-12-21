import "server-only";
import pino, { type DestinationStream, type Logger } from "pino";
import { type LogSettings, loadLogSettings } from "@/server/log-settings";
import { currentRequestId } from "@/server/request-context";

// The log baseline: one JSON object per line on stdout with time (RFC 3339,
// UTC), level, msg, service, env, and version, plus request_id inside a
// request. APP_ENV=development prints readable lines instead.
export function createLogger(
  settings: LogSettings,
  destination: DestinationStream = defaultDestination(settings),
): Logger {
  return pino(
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
      },
      mixin: () => {
        const requestId = currentRequestId();

        return requestId ? { request_id: requestId } : {};
      },
      redact: {
        paths: [
          "req.headers.authorization",
          "req.headers.cookie",
          "password",
          "token",
          "secret",
          "otp",
        ],
        censor: "[redacted]",
      },
    },
    destination,
  );
}

function defaultDestination(settings: LogSettings): DestinationStream {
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

export const logger = createLogger(loadLogSettings());
