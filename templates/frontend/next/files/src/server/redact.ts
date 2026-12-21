// The log baseline's redaction. Fields named after credential headers are
// dropped; secret-looking keys keep their name but lose their value. Keys match
// in any case and at any depth, a dotted key such as "user.password" matches
// on its last segment, and "-" matches "_". Query strings and bodies are never logged at
// all, so they are not handled here.

export const CENSORED = "[REDACTED]";

const DROPPED = new Set(["authorization", "cookie", "set_cookie", "x_api_key", "proxy_authorization"]);
const CENSORED_KEYS = new Set(["password", "token", "access_token", "refresh_token", "secret", "otp", "api_key"]);

// The part of a key that is matched: its last dotted segment, lowercase, with
// "-" read as "_".
function lastSegment(key: string): string {
  const name = key.toLowerCase().replaceAll("-", "_");

  return name.slice(name.lastIndexOf(".") + 1);
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  if (value === null || typeof value !== "object") {
    return false;
  }

  const prototype = Object.getPrototypeOf(value);

  return prototype === Object.prototype || prototype === null;
}

// Returns a redacted copy of plain objects and arrays. Other values (errors,
// dates, class instances) are returned as they are for pino's serializers.
export function redact<T>(value: T, seen: WeakSet<object> = new WeakSet()): T {
  if (Array.isArray(value)) {
    if (seen.has(value)) {
      return value;
    }

    seen.add(value);

    return value.map((item) => redact(item, seen)) as T;
  }

  if (!isPlainObject(value) || seen.has(value)) {
    return value;
  }

  seen.add(value);
  const copy: Record<string, unknown> = {};

  for (const [key, nested] of Object.entries(value)) {
    const name = lastSegment(key);

    if (DROPPED.has(name)) {
      continue;
    }

    copy[key] = CENSORED_KEYS.has(name) ? CENSORED : redact(nested, seen);
  }

  return copy as T;
}
