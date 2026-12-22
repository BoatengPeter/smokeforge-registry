import "server-only";
import { withIsolationScope } from "@sentry/node";
import type { RequestContext } from "@/server/request-context";

// Gives a request its own Sentry scope: every event in it names the request, and
// what a handler adds with Sentry.setContext never ends up in the event of
// another request. The names go on the scope and not in beforeSend because
// Next.js bundles instrumentation.ts apart from the Route Handlers, with a
// request context of its own that is always empty.
export function isolate<T>({ requestId, method, route }: RequestContext, work: () => T): () => T {
  return () =>
    withIsolationScope((scope) => {
      scope.setTags({ request_id: requestId, "http.request.method": method, "http.route": route });
      scope.setTransactionName([method, route].filter(Boolean).join(" "));

      return work();
    });
}
