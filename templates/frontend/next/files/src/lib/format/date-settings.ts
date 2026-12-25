// Checks for the settings behind src/lib/format/date.ts, used by src/lib/env.ts.
// The server decides: a browser with less locale data must not fail on a value
// the server accepted.
const inBrowser = typeof window !== "undefined";

export function isLocale(value: string): boolean {
  if (inBrowser) return true;

  try {
    return Intl.DateTimeFormat.supportedLocalesOf(value).length === 1;
  } catch {
    return false;
  }
}

export function isTimeZone(value: string): boolean {
  if (inBrowser) return true;
  // An offset such as +01:00 is not a time zone: it has no daylight saving time.
  if (/^[+-]/.test(value)) return false;

  try {
    new Intl.DateTimeFormat("en-US", { timeZone: value });

    return true;
  } catch {
    return false;
  }
}
