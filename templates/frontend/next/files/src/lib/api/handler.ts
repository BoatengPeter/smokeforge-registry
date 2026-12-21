import "server-only";
import { toErrorResponse } from "@/lib/api/error-response";
import { REQUEST_ID_HEADER, resolveRequestId } from "@/lib/request-id";
import { logger } from "@/server/logger";
import { withRequestId } from "@/server/request-context";

export type ApiHandler = (request: Request) => Response | Promise<Response>;

// Wraps a Route Handler: errors become the shared error shape, and every log
// line written while it runs carries the request's id (set by src/proxy.ts).
export function withApi(handler: ApiHandler): ApiHandler {
  return (request) => {
    const requestId = resolveRequestId(request.headers.get(REQUEST_ID_HEADER));

    return withRequestId(requestId, async () => {
      logger.debug({ method: request.method }, "started processing request");

      try {
        return await handler(request);
      } catch (error) {
        return toErrorResponse(error);
      }
    });
  };
}
