// Request IDs for the log baseline. A valid incoming X-Request-ID (at most 128
// characters of A-Z, a-z, 0-9, ".", "_", "-") is kept; anything else becomes a
// UUIDv7. Runs in the proxy and in Route Handlers, so it uses only Web APIs.

export const REQUEST_ID_HEADER = "x-request-id";

const VALID_REQUEST_ID = /^[A-Za-z0-9._-]{1,128}$/;

export function isValidRequestId(
  value: string | null | undefined,
): value is string {
  return typeof value === "string" && VALID_REQUEST_ID.test(value);
}

// Keeps a valid incoming ID; never lets an unchecked value reach logs.
export function resolveRequestId(incoming: string | null | undefined): string {
  return isValidRequestId(incoming) ? incoming : uuidv7();
}

// RFC 9562 UUIDv7: a 48-bit millisecond timestamp followed by random bits.
function uuidv7(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);

  let milliseconds = Date.now();
  for (let index = 5; index >= 0; index -= 1) {
    bytes[index] = milliseconds % 256;
    milliseconds = Math.floor(milliseconds / 256);
  }

  bytes[6] = (bytes[6] & 0x0f) | 0x70;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;

  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0"));

  return [
    hex.slice(0, 4).join(""),
    hex.slice(4, 6).join(""),
    hex.slice(6, 8).join(""),
    hex.slice(8, 10).join(""),
    hex.slice(10).join(""),
  ].join("-");
}
