import { loadLogSettings } from "@/server/log-settings";

type Environment = Record<string, string | undefined>;

// Optional behaviours that are on. Names only, never setting values.
export function enabledFeatures(source: Environment): string[] {
  return source.NEXT_PUBLIC_API_URL ? ["external_api"] : [];
}

// Checks the log settings, then writes the startup line now and the shutdown
// line when the process exits. Invalid settings stop the process: Next.js
// would otherwise keep serving errors with no usable logs.
export async function startLifecycleLogging(
  source: Environment = process.env,
): Promise<void> {
  try {
    loadLogSettings(source);
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
  }

  const { logger } = await import("@/server/logger");
  const address = `${source.HOSTNAME ?? "0.0.0.0"}:${source.PORT ?? "3000"}`;

  logger.info(
    { address, features: enabledFeatures(source).join(",") },
    "server started",
  );
  process.once("exit", () => logger.info("server stopped"));
}
