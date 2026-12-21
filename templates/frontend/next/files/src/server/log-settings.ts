import { isIP } from "node:net";
import { z } from "zod";
import packageJson from "../../package.json";

// An IP address or a CIDR range such as 10.0.0.0/8.
function isNetwork(value: string): boolean {
  const [address, prefix, extra] = value.split("/");
  const version = isIP(address ?? "");

  if (!version || extra !== undefined) {
    return false;
  }

  if (prefix === undefined) {
    return true;
  }

  const bits = Number(prefix);

  return /^\d{1,3}$/.test(prefix) && bits <= (version === 4 ? 32 : 128);
}

// The log baseline's settings. Invalid values stop the server at startup
// instead of silently hiding logs. "silent" exists for the test suite.
const logSettingsSchema = z.object({
  APP_ENV: z.enum(["development", "staging", "production"]),
  LOG_LEVEL: z.preprocess(
    (value) => (typeof value === "string" ? value.toLowerCase() : value),
    z.enum(["debug", "info", "warn", "error", "silent"]),
  ),
  SERVICE_NAME: z.string().trim().min(1),
  LOG_REQUESTS: z.enum(["true", "false"]).transform((value) => value === "true"),
  TRUSTED_PROXIES: z
    .string()
    .transform((value) =>
      value
        .split(",")
        .map((item) => item.trim())
        .filter(Boolean),
    )
    .refine((items) => items.every(isNetwork), {
      message: "must be comma-separated IP addresses or CIDR ranges",
    }),
});

export type LogSettings = {
  env: "development" | "staging" | "production";
  level: z.infer<typeof logSettingsSchema>["LOG_LEVEL"];
  service: string;
  version: string;
  // One "http request" line per withApi Route Handler request.
  logRequests: boolean;
  // Proxies whose X-Forwarded-For is believed when resolving client.address.
  trustedProxies: string[];
};

type Environment = Record<string, string | undefined>;

export function loadLogSettings(source: Environment = process.env): LogSettings {
  const production = source.NODE_ENV === "production";
  const parsed = logSettingsSchema.safeParse({
    APP_ENV: source.APP_ENV ?? (production ? "production" : "development"),
    LOG_LEVEL: source.LOG_LEVEL ?? (production ? "info" : "debug"),
    SERVICE_NAME: source.SERVICE_NAME ?? packageJson.name,
    LOG_REQUESTS: source.LOG_REQUESTS ?? "true",
    TRUSTED_PROXIES: source.TRUSTED_PROXIES ?? "",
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
    logRequests: parsed.data.LOG_REQUESTS,
    trustedProxies: parsed.data.TRUSTED_PROXIES,
  };
}
