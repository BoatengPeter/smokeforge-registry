/** @jest-environment node */

import { loadErrorTrackingSettings } from "@/server/error-tracking/settings";
import packageJson from "../../../package.json";

describe("error tracking settings", () => {
  it.each([undefined, "", "https://key@o1.ingest.sentry.io/7", "http://key:secret@localhost:9000/sentry/7"])(
    "accepts the DSN %j",
    (dsn) => {
      expect(loadErrorTrackingSettings({ SENTRY_DSN: dsn, APP_ENV: "staging" })).toEqual({
        dsn: dsn ?? "",
        environment: "staging",
        release: packageJson.version,
      });
    },
  );

  it.each(["planted", "https://sentry.example/7", "https://planted@sentry.example", "ftp://planted@sentry.example/7"])(
    "names the setting but not the value of the DSN %j",
    (dsn) => {
      expect(() => loadErrorTrackingSettings({ SENTRY_DSN: dsn })).toThrow(/SENTRY_DSN is not a valid Sentry DSN$/);
    },
  );
});
