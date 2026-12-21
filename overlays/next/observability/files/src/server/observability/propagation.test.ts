/** @jest-environment node */

import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { context, propagation, trace } from "@opentelemetry/api";
import { AsyncLocalStorageContextManager } from "@opentelemetry/context-async-hooks";
import { W3CTraceContextPropagator } from "@opentelemetry/core";
import { propagateTraceTo } from "@/server/observability/propagation";

const TRACE_ID = "4bf92f3577b34da6a3ce929d0e0e4736";
const TRACEPARENT = `00-${TRACE_ID}-00f067aa0ba902b7-01`;
const active = trace.setSpanContext(context.active(), {
  traceId: TRACE_ID,
  spanId: "00f067aa0ba902b7",
  traceFlags: 1,
});

// Records the traceparent of each request, by path.
const received: Record<string, string | undefined> = {};

async function listen(redirect?: () => string): Promise<{ server: Server; url: string }> {
  const server = createServer((request, response) => {
    received[request.url ?? ""] = request.headers.traceparent as string | undefined;

    if (redirect && request.url?.endsWith("/away")) {
      response.writeHead(307, { Location: redirect() });
    }

    response.end();
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));

  return { server, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}` };
}

describe("trace propagation", () => {
  let api: Awaited<ReturnType<typeof listen>>;
  let other: Awaited<ReturnType<typeof listen>>;
  let stop: () => void;

  beforeAll(async () => {
    context.setGlobalContextManager(new AsyncLocalStorageContextManager());
    propagation.setGlobalPropagator(new W3CTraceContextPropagator());
    other = await listen();
    api = await listen(() => `${other.url}/redirected`);
    stop = propagateTraceTo([`${api.url}/api/`]);
  });

  afterAll(async () => {
    stop();

    for (const { server } of [api, other]) {
      server.closeAllConnections();
      await new Promise((resolve) => server.close(resolve));
    }
  });

  const get = (url: string) => context.with(active, () => fetch(url));

  it("sends traceparent to the API base URL", async () => {
    await get(`${api.url}/api/v1/ping?page=2`);

    expect(received["/api/v1/ping?page=2"]).toBe(TRACEPARENT);
  });

  it("sends none to another origin, or outside the base path", async () => {
    await get(`${other.url}/api/v1/ping`);
    await get(`${api.url}/apiary`);

    expect(received).toHaveProperty(["/api/v1/ping"], undefined);
    expect(received).toHaveProperty(["/apiary"], undefined);
  });

  it("sends none when the API redirects to another origin", async () => {
    await get(`${api.url}/api/away`);

    expect(received["/api/away"]).toBe(TRACEPARENT);
    expect(received).toHaveProperty(["/redirected"], undefined);
  });
});
