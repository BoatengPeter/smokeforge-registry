import "server-only";
import * as Sentry from "@sentry/node";
import type { Logger } from "pino";
import { completeEvent } from "@/server/error-tracking/report";
import type { ErrorTrackingSettings } from "@/server/error-tracking/settings";
import { FLUSH_TIMEOUT, flushBeforeExit } from "@/server/flush-before-exit";

// Installs the Sentry client for the server. While SENTRY_DSN is empty nothing
// is installed or sent; one info line says so.
export function startErrorTracking(settings: ErrorTrackingSettings, logger: Logger): void {
  if (!settings.dsn) {
    logger.info({ reason: "SENTRY_DSN is empty" }, "error tracking disabled");

    return;
  }

  Sentry.init(sentryOptions(settings));
  logger.info("error tracking enabled");
  flushBeforeExit(async () => {
    if (!(await Sentry.flush(FLUSH_TIMEOUT))) {
      logger.warn("error reports were still pending at shutdown");
    }
  });
}

export function sentryOptions({ dsn, environment, release }: ErrorTrackingSettings): Sentry.NodeOptions {
  return {
    dsn,
    environment,
    release,
    // security: what sendDefaultPii: false was before version 11. No client
    // address, cookies, headers, query strings, or bodies.
    dataCollection: {
      userInfo: false,
      cookies: false,
      httpHeaders: false,
      httpBodies: [],
      urlQueryParams: false,
    },
    // Only what errors need. The default list also watches HTTP requests,
    // console output, and sessions. OpenTelemetry owns tracing: two tracers
    // would disagree.
    defaultIntegrations: false,
    integrations: [
      Sentry.eventFiltersIntegration(),
      Sentry.functionToStringIntegration(),
      Sentry.linkedErrorsIntegration(),
      Sentry.nodeContextIntegration(),
      Sentry.onUncaughtExceptionIntegration(),
      // Next.js already logs these.
      Sentry.onUnhandledRejectionIntegration({ mode: "none" }),
    ],
    // Its hooks rewrite modules as they load, for integrations not used here.
    enableRuntimeChannelInjection: false,
    // Deep enough for redaction to show in what is sent; the default is 3.
    normalizeDepth: 10,
    beforeSend: completeEvent,
  };
}
