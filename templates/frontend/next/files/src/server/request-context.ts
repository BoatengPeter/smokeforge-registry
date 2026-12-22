import "server-only";
import { AsyncLocalStorage } from "node:async_hooks";
// smokeforge:anchor request-context-imports

// `method` and `route` (the pattern in the {name} form) are what an error report
// says about the request; the raw path and query are never in it. `signal` is
// aborted once the client has gone.
export type RequestContext = { requestId: string; method?: string; route?: string; signal?: AbortSignal };

const storage = new AsyncLocalStorage<RequestContext>();

// Runs work as part of one request; every log line written inside it carries
// the request's id as request_id.
export function withRequest<T>(request: RequestContext, work: () => T): T {
  // smokeforge:anchor request-scope
  return storage.run(request, work);
}

export function currentRequest(): RequestContext | undefined {
  return storage.getStore();
}

export function currentRequestId(): string | undefined {
  return currentRequest()?.requestId;
}
