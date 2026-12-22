import { z } from "zod";
import { loadLogSettings } from "@/server/log-settings";

// The message never quotes the value: a DSN is not for the logs.
const errorTrackingSettingsSchema = z.object({
  SENTRY_DSN: z
    .string()
    .trim()
    .regex(/^(?:https?:\/\/[^\s:@/]+(?::[^\s@/]*)?@[^\s@/]+\/(?:[^\s?#]+\/)?\d+)?$/, "is not a valid Sentry DSN")
    .default(""),
});

export type ErrorTrackingSettings = {
  // Empty while error tracking is off.
  dsn: string;
  environment: string;
  release: string;
};

type Environment = Record<string, string | undefined>;

export function loadErrorTrackingSettings(source: Environment = process.env): ErrorTrackingSettings {
  const parsed = errorTrackingSettingsSchema.safeParse({ SENTRY_DSN: source.SENTRY_DSN });

  if (!parsed.success) {
    const problems = parsed.error.issues.map((issue) => `${issue.path.join(".")} ${issue.message}`).join("; ");

    throw new Error(`Invalid error tracking configuration: ${problems}`);
  }

  const { env: environment, version: release } = loadLogSettings(source);

  return { dsn: parsed.data.SENTRY_DSN, environment, release };
}
