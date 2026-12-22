/** @jest-environment node */

import { context, trace, TraceFlags } from "@opentelemetry/api";
import { AsyncLocalStorageContextManager } from "@opentelemetry/context-async-hooks";
import * as Sentry from "@sentry/node";
import { AppError } from "@/lib/api/app-error";
import { withApi } from "@/lib/api/handler";
import { reportError, reportRequestError } from "@/server/error-tracking/report";
import { sentryOptions, startErrorTracking } from "@/server/error-tracking/start";
import { createLogger } from "@/server/logger";

const PLANTED = "planted-credential-value";
const TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736";
const sent: Sentry.ErrorEvent[] = [];

beforeAll(() => {
  context.setGlobalContextManager(new AsyncLocalStorageContextManager());
  Sentry.init({
    ...sentryOptions({ dsn: "https://key@sentry.example/1", environment: "staging", release: "1.2.3" }),
    transport: () => ({
      send: async ([, items]) => {
        for (const [header, payload] of items) {
          if (header.type === "event") {
            sent.push(payload as Sentry.ErrorEvent);
          }
        }

        return {};
      },
      flush: async () => true,
    }),
  });
});

beforeEach(() => {
  sent.length = 0;
});

async function events() {
  await Sentry.flush();

  return sent;
}

function get(route: string, handler: () => Response, init?: RequestInit) {
  const headers = { "x-request-id": "request-1", authorization: PLANTED, cookie: PLANTED };

  return withApi(route, handler)(new Request(`http://localhost/api/items/7?token=${PLANTED}`, { headers, ...init }));
}

it("stays silent without a DSN and says so", () => {
  const lines: Record<string, unknown>[] = [];
  const logger = createLogger(
    { env: "staging", level: "info", service: "web", version: "1.2.3" },
    { write: (line: string) => lines.push(JSON.parse(line)) },
  );

  startErrorTracking({ dsn: "", environment: "staging", release: "1.2.3" }, logger);

  expect(lines).toEqual([
    expect.objectContaining({ level: "info", msg: "error tracking disabled", reason: "SENTRY_DSN is empty" }),
  ]);
});

it("reports a thrown error once, with its request and without a made-up trace", async () => {
  const response = await get("/api/items/[id]", () => {
    throw new Error("no item", { cause: new Error("connection refused") });
  });

  expect(response.status).toBe(500);
  const [event, ...others] = await events();
  expect(others).toEqual([]);
  expect(event).toMatchObject({
    release: "1.2.3",
    environment: "staging",
    transaction: "GET /api/items/{id}",
    tags: { request_id: "request-1", "http.request.method": "GET", "http.route": "/api/items/{id}" },
  });
  expect(event.exception?.values?.map(({ value }) => value)).toEqual(["connection refused", "no item"]);
  expect(event.exception?.values?.at(-1)?.stacktrace?.frames?.length).toBeGreaterThan(0);
  expect(event.contexts).not.toHaveProperty("trace");
  expect(event.request).toBeUndefined();
  expect(JSON.stringify(event)).not.toContain(PLANTED);
});

it("links the trace of the active span", async () => {
  const span = trace.wrapSpanContext({ traceId: TRACE_ID, spanId: "00f067aa0ba902b7", traceFlags: TraceFlags.SAMPLED });

  context.with(trace.setSpan(context.active(), span), () => reportError(new Error("no item")));

  const [event] = await events();
  expect(event.contexts?.trace).toEqual({ trace_id: TRACE_ID, span_id: "00f067aa0ba902b7" });
});

it("does not report expected errors or requests the client left", async () => {
  await get("/api/items/[id]", () => {
    throw new AppError(404, "not_found", "No such item.");
  });
  await get("/api/items/[id]", () => new Response(null, { status: 500 }));
  await get(
    "/api/items/[id]",
    () => {
      throw new Error("aborted");
    },
    { signal: AbortSignal.abort() },
  );

  expect(await events()).toEqual([]);
});

it("redacts everything that has keys, also a thrown object", async () => {
  await get("/api/items/[id]", () => {
    Sentry.setContext("order", { id: 7, Cookie: PLANTED, Profile: { PassWord: PLANTED } });
    Sentry.setTag("user.token", PLANTED);
    Sentry.addBreadcrumb({ message: "login", data: { OTP: PLANTED } });
    throw { "api-key": PLANTED, plan: "free" };
  });

  const [event] = await events();
  expect(JSON.stringify(event)).not.toContain(PLANTED);
  expect(event.contexts?.order).toEqual({ id: 7, Profile: { PassWord: "[REDACTED]" } });
  expect(event.tags?.["user.token"]).toBe("[REDACTED]");
  expect(JSON.stringify(event.extra)).toContain('"plan":"free"');
});

it("keeps the scope of one request out of the next", async () => {
  await get("/api/first", () => {
    Sentry.setTag("order", 7);

    return new Response();
  });
  await get("/api/second", () => {
    throw new Error("no item");
  });

  const [event] = await events();
  expect(event.tags).not.toHaveProperty("order");
});

it("reports page errors from onRequestError", async () => {
  reportRequestError(
    new Error("no order"),
    { path: `/orders/7?token=${PLANTED}`, method: "GET", headers: { "x-request-id": "request-2", cookie: PLANTED } },
    { routerKind: "App Router", routePath: "/orders/[id]", routeType: "render", renderSource: "react-server-components" } as Parameters<
      typeof reportRequestError
    >[2],
  );

  const [event] = await events();
  expect(event.tags).toMatchObject({ request_id: "request-2", "http.route": "/orders/{id}" });
  expect(JSON.stringify(event)).not.toContain(PLANTED);
});
