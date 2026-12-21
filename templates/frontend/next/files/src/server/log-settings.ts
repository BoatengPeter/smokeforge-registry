import { z } from "zod";
import packageJson from "../../package.json";

// The log baseline's settings. Invalid values stop the server at startup
// instead of silently hiding logs. "silent" exists for the test suite.
const logSettingsSchema = z.object({
  APP_ENV: z.enum(["development", "staging", "production"]),
  LOG_LEVEL: z.preprocess(
    (value) => (typeof value === "string" ? value.toLowerCase() : value),
    z.enum(["debug", "info", "warn", "error", "silent"]),
  ),
  SERVICE_NAME: z.string().trim().min(1),
});

export type LogSettings = {
  env: "development" | "staging" | "production";
  level: z.infer<typeof logSettingsSchema>["LOG_LEVEL"];
  service: string;
  version: string;
};

type Environment = Record<string, string | undefined>;

export function loadLogSettings(source: Environment = process.env): LogSettings {
  const production = source.NODE_ENV === "production";
  const parsed = logSettingsSchema.safeParse({
    APP_ENV: source.APP_ENV ?? (production ? "production" : "development"),
    LOG_LEVEL: source.LOG_LEVEL ?? (production ? "info" : "debug"),
    SERVICE_NAME: source.SERVICE_NAME ?? packageJson.name,
  });

  if (!parsed.success) {
    const problems = parsed.error.issues
      .map((issue) => `${issue.path.join(".")}: ${issue.message}`)
      .join("; ");

    throw new Error(`Invalid logging configuration: ${problems}`);
  }

  return {
    env: parsed.data.APP_ENV,
    level: parsed.data.LOG_LEVEL,
    service: parsed.data.SERVICE_NAME,
    version: packageJson.version,
  };
}
