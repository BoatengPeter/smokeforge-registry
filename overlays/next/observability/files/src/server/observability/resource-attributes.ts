import "server-only";
import type { Logger } from "pino";

// Parses OTEL_RESOURCE_ATTRIBUTES: "key=value,key=value" with percent-encoded
// values. A malformed entry is skipped with a warning that gives its position,
// not its text: the SDK's own reader drops every attribute for one typo.
export function parseResourceAttributes(list: string, logger: Logger): Record<string, string> {
  const attributes = new Map<string, string>();

  for (const [index, entry] of list.split(",").entries()) {
    if (entry.trim() === "") {
      continue;
    }

    const ignore = (reason: string) =>
      logger.warn({ position: index + 1, reason }, "ignored malformed OTEL_RESOURCE_ATTRIBUTES entry");
    const separator = entry.indexOf("=");
    const key = entry.slice(0, Math.max(separator, 0)).trim();

    if (key === "") {
      ignore("not key=value");
      continue;
    }

    try {
      attributes.set(key, decodeURIComponent(entry.slice(separator + 1).trim()));
    } catch {
      ignore("invalid percent-encoding");
    }
  }

  return Object.fromEntries(attributes);
}
