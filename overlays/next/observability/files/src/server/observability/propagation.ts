import "server-only";
import diagnostics from "node:diagnostics_channel";
import { context, propagation } from "@opentelemetry/api";

// What undici, the engine behind fetch, publishes for each request it sends.
type OutgoingRequest = {
  origin?: string | URL | null;
  path: string;
  addHeader(name: string, value: string): unknown;
};

// Adds traceparent to server-side fetches that go to one of the configured API
// base URLs, so the API's spans join this app's trace, and to no other fetch: a
// third party never sees the trace. It hooks each request as it is sent, so a
// redirect from the API to another origin is checked again. Returns a function
// that stops it.
export function propagateTraceTo(baseUrls: string[]): () => void {
  const bases = baseUrls.map((base) => new URL(base));

  const addTrace = (message: unknown) => {
    const { request } = message as { request: OutgoingRequest };

    if (bases.some((base) => isBelow(base, request))) {
      propagation.inject(context.active(), request, {
        set: (carrier, name, value) => carrier.addHeader(name, value),
      });
    }
  };

  diagnostics.subscribe("undici:request:create", addTrace);

  return () => diagnostics.unsubscribe("undici:request:create", addTrace);
}

function isBelow(base: URL, request: OutgoingRequest): boolean {
  if (String(request.origin) !== base.origin) {
    return false;
  }

  const prefix = base.pathname.replace(/\/+$/, "");
  const [path = ""] = request.path.split("?");

  return path === prefix || path.startsWith(`${prefix}/`);
}
