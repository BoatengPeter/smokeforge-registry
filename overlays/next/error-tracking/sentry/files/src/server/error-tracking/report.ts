import "server-only";
import { isSpanContextValid, trace } from "@opentelemetry/api";
import { captureException, type ErrorEvent } from "@sentry/node";
import type { Instrumentation } from "next";
import { routePattern } from "@/lib/api/route-pattern";
import { REQUEST_ID_HEADER, resolveRequestId } from "@/lib/request-id";
import { redact } from "@/server/redact";
import { currentRequest, withRequest } from "@/server/request-context";

// Reports an error nobody handled. It does nothing while SENTRY_DSN is empty.
export function reportError(error: unknown): void {
  // The client has gone; the error is a symptom of that.
  if (currentRequest()?.signal?.aborted) {
    return;
  }

  captureException(error, { mechanism: { type: "generic", handled: false } });
}

// Reports what Next.js hands to onRequestError: errors of pages and Server
// Actions, and of Route Handlers without withApi. withApi answers its errors
// itself, so none is reported twice.
export const reportRequestError: Instrumentation.onRequestError = (error, request, context) => {
  const header = request.headers[REQUEST_ID_HEADER.toLowerCase()];
  const requestId = resolveRequestId(typeof header === "string" ? header : null);

  withRequest({ requestId, method: request.method, route: routePattern(context.routePath) }, () => reportError(error));
};

// The last step before an event is sent, also for one the application captured
// itself. It links the trace, removes the HTTP request, and applies the log baseline's redaction to everything that holds keys. Exception
// messages are free text, like log messages: never put a secret or personal data
// in one.
export function completeEvent(event: ErrorEvent): ErrorEvent {
  const span = trace.getActiveSpan()?.spanContext();
  const contexts = redact({ ...event.contexts });
  // The SDK makes up a trace ID when it has none. It would point nowhere.
  delete contexts.trace;

  if (span && isSpanContextValid(span)) {
    contexts.trace = { trace_id: span.traceId, span_id: span.spanId };
  }

  return {
    ...event,
    request: undefined,
    tags: redact(event.tags),
    contexts,
    extra: redact(event.extra),
    breadcrumbs: redact(event.breadcrumbs),
    sdkProcessingMetadata: { ...event.sdkProcessingMetadata, dynamicSamplingContext: undefined },
  };
}
