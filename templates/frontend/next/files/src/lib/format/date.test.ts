/** @jest-environment node */
type Formatter = typeof import("./date");

const original = process.env;

afterEach(() => {
  process.env = original;
});

// The settings are read once, when the module loads.
async function formatter(settings: { locale?: string; timeZone?: string } = {}) {
  process.env = {
    ...original,
    NEXT_PUBLIC_APP_LOCALE: settings.locale,
    NEXT_PUBLIC_APP_TIME_ZONE: settings.timeZone,
  };
  if (settings.locale === undefined) delete process.env.NEXT_PUBLIC_APP_LOCALE;
  if (settings.timeZone === undefined) delete process.env.NEXT_PUBLIC_APP_TIME_ZONE;

  let loaded!: Formatter;
  await jest.isolateModulesAsync(async () => {
    loaded = await import("./date");
  });

  return loaded;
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

  it("uses the configured locale", async () => {
    const { formatRelative } = await formatter({ locale: "fr-FR" });

    expect(formatRelative("2026-03-01T14:00:00Z", instant)).toBe("il y a 5 minutes");
  });
});

describe("invalid settings", () => {
  it.each(["en_US", "english", "not a locale"])("rejects the locale %s", async (locale) => {
    await expect(formatter({ locale })).rejects.toThrow("NEXT_PUBLIC_APP_LOCALE");
  });

  it.each(["Africa/Atlantis", "GMT+1", "+01:00"])("rejects the time zone %s", async (timeZone) => {
    await expect(formatter({ timeZone })).rejects.toThrow("NEXT_PUBLIC_APP_TIME_ZONE");
  });
});
