/** @jest-environment node */

import { isValidRequestId, resolveRequestId } from "@/lib/request-id";

const UUID_V7 =
  /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

describe("request ids", () => {
  it.each(["client-id_1.2-ABC", "a".repeat(128)])("keeps %s", (sent) => {
    expect(isValidRequestId(sent)).toBe(true);
    expect(resolveRequestId(sent)).toBe(sent);
  });

  it.each(["a".repeat(129), "bad id;<script>", "", null])(
    "replaces %p with a UUIDv7",
    (sent) => {
      expect(resolveRequestId(sent)).toMatch(UUID_V7);
    },
  );

  it("generates ids that sort by creation time", () => {
    const first = resolveRequestId(null);
    const later = resolveRequestId(null);

    expect(first.slice(0, 13) <= later.slice(0, 13)).toBe(true);
  });
});
