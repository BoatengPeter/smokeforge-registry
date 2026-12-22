import * as Sentry from "@sentry/browser";
import { redact } from "@/server/redact";

// Reports uncaught errors and unhandled rejections of the browser, then the ones
// in `early` that happened before this module was loaded.
export function startBrowserErrorTracking(dsn: string, early: unknown[] = []): void {
  Sentry.init(browserOptions(dsn));

  for (const error of early) {
    Sentry.captureException(error, { mechanism: { type: "generic", handled: false } });
  }
}

// Both values are fixed when the app is built; next.config.ts sets them.
export function browserOptions(dsn: string): Sentry.BrowserOptions {
  return {
    dsn,
    environment: process.env.NEXT_PUBLIC_APP_ENV,
    release: process.env.NEXT_PUBLIC_APP_VERSION,
    // security: what sendDefaultPii: false was before version 11.
    dataCollection: {
      userInfo: false,
      cookies: false,
      httpHeaders: false,
      httpBodies: [],
      urlQueryParams: false,
    },
    // Only what errors need: no breadcrumbs of clicks, requests, and console
    // output, no sessions, no replay, no tracing.
    defaultIntegrations: false,
    integrations: [
      Sentry.eventFiltersIntegration(),
      Sentry.functionToStringIntegration(),
      Sentry.browserApiErrorsIntegration(),
      Sentry.globalHandlersIntegration(),
      Sentry.linkedErrorsIntegration(),
      Sentry.dedupeIntegration(),
    ],
    beforeSend: completeBrowserEvent,
  };
}

// The page's path is kept; its query string and fragment can hold tokens. The
// trace is one the SDK made up: the browser is not traced.
export function completeBrowserEvent(event: Sentry.ErrorEvent): Sentry.ErrorEvent {
  const contexts = redact({ ...event.contexts });
  delete contexts.trace;

  return {
    ...event,
    request: { url: `${location.origin}${location.pathname}` },
    tags: redact(event.tags),
    contexts,
    extra: redact(event.extra),
    breadcrumbs: redact(event.breadcrumbs),
    sdkProcessingMetadata: { ...event.sdkProcessingMetadata, dynamicSamplingContext: undefined },
  };
}
