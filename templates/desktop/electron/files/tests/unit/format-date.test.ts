import { afterEach, describe, expect, it, vi } from "vitest";

import { checkDateSettings } from "../../src/renderer/src/lib/format/date-settings";

afterEach(() => {
  vi.unstubAllEnvs();
});

// The settings are read once, when the module loads.
async function formatter(settings: { locale?: string; timeZone?: string } = {}) {
  vi.stubEnv("VITE_APP_LOCALE", settings.locale);
  vi.stubEnv("VITE_APP_TIME_ZONE", settings.timeZone);
  vi.resetModules();

  return import("../../src/renderer/src/lib/format/date");
}

const instant = "2026-03-01T14:05:00Z";

describe("with the default settings", () => {
  it("formats in en-US and UTC", async () => {
    const { formatDate, formatTime, formatDateTime } = await formatter();

    expect(formatDate(instant)).toBe("Mar 1, 2026");
    expect(formatTime(instant)).toBe("2:05 PM");
    expect(formatDateTime(instant)).toBe("Mar 1, 2026, 2:05 PM");
  });

  it("treats empty settings as unset", async () => {
    const { formatDateTime } = await formatter({ locale: "", timeZone: "" });

    expect(formatDateTime(instant)).toBe("Mar 1, 2026, 2:05 PM");
  });

  it("accepts a Date and a timestamp", async () => {
    const { formatDate } = await formatter();

    expect(formatDate(new Date(instant))).toBe("Mar 1, 2026");
    expect(formatDate(Date.UTC(2026, 2, 1))).toBe("Mar 1, 2026");
  });

  it("throws on an invalid date instead of showing one", async () => {
    const { formatDate } = await formatter();

    expect(() => formatDate("not a date")).toThrow(RangeError);
  });
});

describe("with other settings", () => {
  it("formats in en-GB and Africa/Accra", async () => {
    const { formatDate, formatTime, formatDateTime } = await formatter({
      locale: "en-GB",
      timeZone: "Africa/Accra",
    });

    expect(formatDate(instant)).toBe("1 Mar 2026");
    expect(formatTime(instant)).toBe("14:05");
    expect(formatDateTime(instant)).toBe("1 Mar 2026, 14:05");
  });

  it("moves an instant into the configured time zone", async () => {
    const { formatDateTime } = await formatter({ locale: "en-GB", timeZone: "Asia/Tokyo" });

    expect(formatDateTime("2026-03-01T18:30:00Z")).toBe("2 Mar 2026, 03:30");
  });

  it("keeps the day of a date without a time", async () => {
    const { formatDate } = await formatter({ timeZone: "America/New_York" });

    expect(formatDate("2026-03-01")).toBe("Mar 1, 2026");
  });
});

describe("formatRelative", () => {
  it.each([
    ["2026-03-01T14:04:30Z", "now"],
    ["2026-03-01T14:00:00Z", "5 minutes ago"],
    ["2026-03-01T17:05:00Z", "in 3 hours"],
    ["2026-02-27T14:05:00Z", "2 days ago"],
    ["2026-02-15T14:05:00Z", "2 weeks ago"],
    ["2025-12-01T14:05:00Z", "3 months ago"],
    ["2024-02-01T14:05:00Z", "2 years ago"],
  ])("shows %s as %s", async (value, text) => {
    const { formatRelative } = await formatter();

    expect(formatRelative(value, instant)).toBe(text);
  });

  it("compares with the current time by default", async () => {
    const { formatRelative } = await formatter();
    vi.useFakeTimers({ now: new Date(instant) });

    try {
      expect(formatRelative("2026-03-01T14:00:00Z")).toBe("5 minutes ago");
    } finally {
      vi.useRealTimers();
    }
  });

  it("uses the configured locale", async () => {
    const { formatRelative } = await formatter({ locale: "fr-FR" });

    expect(formatRelative("2026-03-01T14:00:00Z", instant)).toBe("il y a 5 minutes");
  });
});

describe("checkDateSettings", () => {
  it.each([
    ["unset values", {}],
    ["empty values", { VITE_APP_LOCALE: "", VITE_APP_TIME_ZONE: "" }],
    ["a locale and a time zone", { VITE_APP_LOCALE: "en-GB", VITE_APP_TIME_ZONE: "Africa/Accra" }],
  ])("accepts %s", (_name, env) => {
    expect(() => checkDateSettings(env)).not.toThrow();
  });

  it.each(["en_US", "english", "not a locale"])("rejects the locale %s", (locale) => {
    expect(() => checkDateSettings({ VITE_APP_LOCALE: locale })).toThrow("VITE_APP_LOCALE");
  });

  it.each(["Africa/Atlantis", "GMT+1", "+01:00"])("rejects the time zone %s", (timeZone) => {
    expect(() => checkDateSettings({ VITE_APP_TIME_ZONE: timeZone })).toThrow("VITE_APP_TIME_ZONE");
  });
});
