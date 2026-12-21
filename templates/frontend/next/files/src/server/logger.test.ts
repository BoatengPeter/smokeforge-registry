/** @jest-environment node */

import { createLogger, formatConsoleLine } from "@/server/logger";
import { withRequestId } from "@/server/request-context";

function capture() {
  const lines: Record<string, unknown>[] = [];
  const logger = createLogger(
    { env: "staging", level: "info", service: "web", version: "1.2.3" },
    { write: (line: string) => lines.push(JSON.parse(line)) },
  );

  return { lines, logger };
}

describe("logger", () => {
  it("writes the shared log baseline fields", () => {
    const { lines, logger } = capture();

    logger.debug("hidden");
    logger.warn({ route: "/api/health" }, "slow request");

    expect(lines).toHaveLength(1);
    expect(lines[0]).toMatchObject({
      level: "warn",
      msg: "slow request",
      service: "web",
      env: "staging",
      version: "1.2.3",
      route: "/api/health",
    });
    expect(lines[0].time).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z$/);
  });

  it("adds the request id inside a request", () => {
    const { lines, logger } = capture();

    withRequestId("client-id", () => logger.info("inside"));
    logger.info("outside");

    expect(lines[0].request_id).toBe("client-id");
    expect(lines[1]).not.toHaveProperty("request_id");
  });

  it("formats development lines for people", () => {
    const line = formatConsoleLine(
      JSON.stringify({
        level: "info",
        time: "2026-12-21T10:00:00.123Z",
        service: "web",
        env: "development",
        version: "0.1.0",
        msg: "server started",
        address: "0.0.0.0:3000",
      }),
    );

    expect(line).toBe("10:00:00.123 INFO  server started address=0.0.0.0:3000\n");
  });
});
