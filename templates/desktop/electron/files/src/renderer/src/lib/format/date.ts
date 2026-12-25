import { dateSettings } from "./date-settings";

// The only place that formats dates. The locale and the time zone are project
// settings, fixed when the app is built, not the computer's.

export type DateValue = Date | string | number;

/** For what formats itself, such as Intl.NumberFormat and the shadcn Calendar. */
export const { locale, timeZone } = dateSettings(import.meta.env);

const dateFormat = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone });
const calendarDateFormat = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeZone: "UTC" });
const timeFormat = new Intl.DateTimeFormat(locale, { timeStyle: "short", timeZone });
const dateTimeFormat = new Intl.DateTimeFormat(locale, {
  dateStyle: "medium",
  timeStyle: "short",
  timeZone,
});
const relativeFormat = new Intl.RelativeTimeFormat(locale);
const nowFormat = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });

const CALENDAR_DATE = /^\d{4}-\d{2}-\d{2}$/;

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const UNITS = [
  ["year", 365 * DAY],
  ["month", 30 * DAY],
  ["week", 7 * DAY],
  ["day", DAY],
  ["hour", HOUR],
  ["minute", MINUTE],
] as const;

// Engines disagree on the space before AM and PM: some use a narrow one.
function format(formatter: Intl.DateTimeFormat, value: DateValue): string {
  return formatter.format(new Date(value)).replaceAll("\u202f", " ");
}

/** "Mar 1, 2026". A date without a time ("2026-03-01") keeps its day in every time zone. */
export function formatDate(value: DateValue): string {
  const isCalendarDate = typeof value === "string" && CALENDAR_DATE.test(value);

  return format(isCalendarDate ? calendarDateFormat : dateFormat, value);
}

/** "2:05 PM" */
export function formatTime(value: DateValue): string {
  return format(timeFormat, value);
}

/** "Mar 1, 2026, 2:05 PM" */
export function formatDateTime(value: DateValue): string {
  return format(dateTimeFormat, value);
}

/** "5 minutes ago", "in 3 hours", or "now" within a minute. */
export function formatRelative(value: DateValue, now: DateValue = Date.now()): string {
  const elapsed = new Date(value).getTime() - new Date(now).getTime();
  const unit = UNITS.find(([, length]) => Math.abs(elapsed) >= length);

  if (!unit) {
    return nowFormat.format(Math.trunc(elapsed / MINUTE), "second");
  }

  const [name, length] = unit;

  return relativeFormat.format(Math.trunc(elapsed / length), name);
}
