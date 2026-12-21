/** @jest-environment node */

import { withApi } from "@/lib/api/handler";
import { currentRequestId } from "@/server/request-context";

async function seenRequestId(sent?: string) {
  let seen: string | undefined;
  const handler = withApi(() => {
    seen = currentRequestId();
    return new Response(null, { status: 204 });
  });

  await handler(
    new Request("http://localhost/api/health", {
      headers: sent ? { "x-request-id": sent } : {},
    }),
  );

  return seen;
}

describe("withApi", () => {
  it("runs the handler inside the request's id", async () => {
    await expect(seenRequestId("client-id")).resolves.toBe("client-id");
  });

  it("replaces an invalid id", async () => {
    const seen = await seenRequestId("bad id;<script>");

    expect(seen).toMatch(/^[0-9a-f-]{36}$/);
  });
});
