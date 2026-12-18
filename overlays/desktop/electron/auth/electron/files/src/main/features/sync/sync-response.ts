export type FailedPush = "conflict" | "retry" | "rejected";

/**
 * Decides what a failed outbox push means. A 409 is a version conflict unless
 * the first request with the same idempotency key is still running, which only
 * needs the same request again later.
 */
export function classifyFailedPush(status: number, code?: string): FailedPush {
  if (status === 409) {
    return code === "idempotency_in_progress" ? "retry" : "conflict";
  }

  return status === 408 || status === 429 || status >= 500 ? "retry" : "rejected";
}
