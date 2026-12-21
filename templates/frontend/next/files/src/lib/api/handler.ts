import "server-only";
import { toErrorResponse } from "@/lib/api/error-response";
import { REQUEST_ID_HEADER, resolveRequestId } from "@/lib/request-id";
import { clientAddress } from "@/server/client-address";
import { logger, logSettings } from "@/server/logger";
import { withRequestId } from "@/server/request-context";
import { traceRequest } from "@/server/telemetry";

export type ApiHandler = (request: Request) => Response | Promise<Response>;

export type ApiOptions = {
  // A health or readiness probe: its successful requests are not logged, and
  // none are traced or measured. List the route in src/lib/api/probes.ts too.
  probe?: boolean;
};

// Wraps a Route Handler. `route` is the handler's route pattern, as its folder
// spells it ("/api/items/[id]"; src/app/api/routes.test.ts keeps the two in
// step). Next.js does not tell a Route Handler which pattern matched, so this
// is what http.route records, in the {name} form every stack shares
// ("/api/items/{id}"). Each request gets a server span and request metrics (see
// src/server/telemetry.ts). Errors become the shared error shape, every log
// line written while the handler runs carries the request's id (set by
// src/proxy.ts), and one "http request" line is written per request unless
// LOG_REQUESTS=false. Page renders are not logged.
export function withApi(route: string, handler: ApiHandler, options: ApiOptions = {}): ApiHandler {
  const pattern = routePattern(route);

  return (request) => {
    const requestId = resolveRequestId(request.headers.get(REQUEST_ID_HEADER));

    const serve = async () => {
      const started = performance.now();
      let response: Response;

      try {
        response = await handler(request);
      } catch (error) {
        response = toErrorResponse(error);
      }

      logRequest(request, pattern, response.status, performance.now() - started, options);

      return response;
    };

    return withRequestId(requestId, () =>
      options.probe ? serve() : traceRequest(request, pattern, logSettings.trustedProxies, serve),
    );
  };
}

// "[id]", "[...path]", and "[[...slug]]" become "{id}", "{path}", and "{slug}".
function routePattern(route: string): string {
  return route.replace(/\[{1,2}(?:\.\.\.)?([^\]]+)\]{1,2}/g, "{$1}");
}

// The request line has the same fields in every stack. The level follows the
// status: info below 400, warn for 4xx, error for 5xx. The raw path, query
// string, headers, and bodies are never logged.
function logRequest(request: Request, route: string, status: number, elapsed: number, options: ApiOptions) {
  const settings = logSettings;

  if (!settings.logRequests || (options.probe && status < 400)) {
    return;
  }

  const fields = {
    "http.request.method": request.method,
    "http.route": route,
    "http.response.status_code": status,
    duration_ms: Math.round(elapsed * 1000) / 1000,
    "client.address": clientAddress(request.headers, settings.trustedProxies),
  };

  if (status >= 500) {
    logger.error(fields, "http request");
  } else if (status >= 400) {
    logger.warn(fields, "http request");
  } else {
    logger.info(fields, "http request");
  }
}
