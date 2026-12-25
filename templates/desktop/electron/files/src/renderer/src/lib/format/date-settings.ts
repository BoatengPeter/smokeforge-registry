// The settings behind date.ts. electron.vite.config.ts checks them with
// checkDateSettings, so an invalid value stops the build and `make dev`. The renderer
// only reads them: Electron ships less locale data than Node.js, and a value that the
// build accepted must not stop the app.

type DateEnv = { VITE_APP_LOCALE?: string; VITE_APP_TIME_ZONE?: string };

export function dateSettings(env: DateEnv) {
  return {
    locale: env.VITE_APP_LOCALE || "en-US",
    timeZone: env.VITE_APP_TIME_ZONE || "UTC",
  };
}

export function checkDateSettings(env: DateEnv): void {
  const { locale, timeZone } = dateSettings(env);

  if (!isLocale(locale)) {
    throw new Error(
      `Invalid environment: VITE_APP_LOCALE is "${locale}". Use a BCP 47 locale such as en-US or en-GB.`,
    );
  }
  if (!isTimeZone(timeZone)) {
    throw new Error(
      `Invalid environment: VITE_APP_TIME_ZONE is "${timeZone}". Use an IANA time zone such as UTC or Africa/Accra.`,
    );
  }
}

function isLocale(value: string): boolean {
  try {
    return Intl.DateTimeFormat.supportedLocalesOf(value).length === 1;
  } catch {
    return false;
  }
}

function isTimeZone(value: string): boolean {
  // An offset such as +01:00 is not a time zone: it has no daylight saving time.
  if (/^[+-]/.test(value)) return false;

  try {
    new Intl.DateTimeFormat("en-US", { timeZone: value });

    return true;
  } catch {
    return false;
  }
}
