/** @jest-environment node */

import { AppError } from "@/lib/api/app-error";
import { withApi } from "@/lib/api/handler";
import { trackPeerAddresses } from "@/server/client-address";
import { currentRequestId } from "@/server/request-context";

const mockLines: Record<string, unknown>[] = [];
const mockSettings = { logRequests: true, trustedProxies: [] as string[] };

jest.mock("@/server/logger", () => {
  const actual = jest.requireActual("@/server/logger");

  return {
    ...actual,
    get logSettings() {
      return { env: "staging", level: "debug", service: "web", version: "1.0.0", ...mockSettings };
    },
    logger: actual.createLogger(
      { env: "staging", level: "debug", service: "web", version: "1.0.0" },
      { write: (line: string) => mockLines.push(JSON.parse(line)) },
    ),
  };
});

// The peer header is what trackPeerAddresses sets from the socket.
beforeAll(() => trackPeerAddresses());

beforeEach(() => {
  mockLines.length = 0;
  mockSettings.logRequests = true;
  mockSettings.trustedProxies = [];
});

function call(handler: ReturnType<typeof withApi>, headers: Record<string, string> = {}) {
  return handler(new Request("http://localhost/api/items/4f1c9a?token=secret", { headers }));
}

function requestLines() {
  return mockLines.filter((line) => line.msg === "http request");
}

describe("withApi", () => {
  it("runs the handler inside the request's id", async () => {
    let seen: string | undefined;
    await call(
      withApi("/api/items/[id]", () => {
        seen = currentRequestId();
        return new Response(null, { status: 204 });
      }),
      { "x-request-id": "client-id" },
    );

    expect(seen).toBe("client-id");
  });

  it("replaces an invalid id", async () => {
    let seen: string | undefined;
    await call(
      withApi("/api/items/[id]", () => {
        seen = currentRequestId();
        return new Response(null, { status: 204 });
      }),
      { "x-request-id": "bad id;<script>" },
    );

    expect(seen).toMatch(/^[0-9a-f-]{36}$/);
  });

  it("writes one request line with the route pattern", async () => {
    await call(withApi("/api/items/[id]", () => new Response(null, { status: 204 })), {
      "x-request-id": "client-id",
      "x-peer-address": "198.51.100.1",
    });

    const lines = requestLines();
    expect(lines).toHaveLength(1);
    expect(lines[0]).toMatchObject({
      level: "info",
      "http.request.method": "GET",
      "http.route": "/api/items/{id}",
      "http.response.status_code": 204,
      request_id: "client-id",
      "client.address": "198.51.100.1",
    });
    expect(lines[0].duration_ms).toEqual(expect.any(Number));
    expect(JSON.stringify(mockLines)).not.toMatch(/4f1c9a|secret/);
  });

  it("adds no trace to log lines without the observability feature", async () => {
    await call(withApi("/api/items/[id]", () => new Response(null, { status: 204 })), {
      traceparent: "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
    });

    expect(requestLines()[0]).not.toHaveProperty("trace_id");
  });

  it("logs catch-all segments in the shared {name} form", async () => {
    await call(withApi("/api/files/[...path]", () => new Response(null, { status: 204 })));
    await call(withApi("/api/docs/[[...slug]]", () => new Response(null, { status: 204 })));

    expect(requestLines().map((line) => line["http.route"])).toEqual(["/api/files/{path}", "/api/docs/{slug}"]);
  });

  it("logs client errors at warn and server errors at error", async () => {
    await call(withApi("/api/items/[id]", () => {
      throw new AppError(404, "not_found", "Resource not found.");
    }));
    await call(withApi("/api/items/[id]", () => new Response(null, { status: 503 })));

    expect(requestLines().map((line) => line.level)).toEqual(["warn", "error"]);
  });

  it("logs a thrown error with its stack and answers the error contract", async () => {
    const response = await call(
      withApi("/api/items/[id]", () => {
        throw new Error("boom");
      }),
      { "x-request-id": "panic-id" },
    );

    expect(response.status).toBe(500);
    await expect(response.json()).resolves.toEqual({
      error: { code: "internal_error", message: "An unexpected error occurred." },
    });

    const panic = mockLines.find((line) => line.msg === "panic recovered");
    expect(panic).toMatchObject({ level: "error", request_id: "panic-id", panic: "boom" });
    expect(panic?.stack).toEqual(expect.stringContaining("Error: boom"));
    expect(requestLines()[0]).toMatchObject({ level: "error", "http.response.status_code": 500 });
  });

  it("skips successful probes and logs failing ones", async () => {
    await call(withApi("/api/health", () => new Response(null, { status: 200 }), { probe: true }));
    expect(requestLines()).toHaveLength(0);

    await call(withApi("/api/ready", () => new Response(null, { status: 503 }), { probe: true }));
    expect(requestLines()).toEqual([expect.objectContaining({ level: "error" })]);
  });

  it("writes no request line with LOG_REQUESTS=false", async () => {
    mockSettings.logRequests = false;

    await call(withApi("/api/items/[id]", () => new Response(null, { status: 204 })));

    expect(requestLines()).toHaveLength(0);
  });

  it("honours X-Forwarded-For only from a trusted proxy", async () => {
    const handler = withApi("/api/items/[id]", () => new Response(null, { status: 204 }));
    const headers = { "x-peer-address": "10.0.0.2", "x-forwarded-for": "198.51.100.7" };

    await call(handler, headers);
    mockSettings.trustedProxies = ["10.0.0.0/8"];
    await call(handler, headers);

    expect(requestLines().map((line) => line["client.address"])).toEqual(["10.0.0.2", "198.51.100.7"]);
  });
});
