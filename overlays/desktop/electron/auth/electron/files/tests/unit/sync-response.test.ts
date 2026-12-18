import { describe, expect, it } from "vitest";
import { classifyFailedPush } from "../../src/main/features/sync/sync-response";

describe("classifyFailedPush", () => {
  it.each([
    [409, "version_conflict", "conflict"],
    [409, undefined, "conflict"],
    [409, "idempotency_in_progress", "retry"],
    [422, "idempotency_key_reused", "rejected"],
    [429, "rate_limited", "retry"],
    [504, "request_timeout", "retry"],
  ] as const)("maps %s %s to %s", (status, code, expected) => {
    expect(classifyFailedPush(status, code)).toBe(expected);
  });
});
