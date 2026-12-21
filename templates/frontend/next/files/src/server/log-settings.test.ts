/** @jest-environment node */

import { loadLogSettings } from "@/server/log-settings";

describe("log settings", () => {
  it("reads the environment", () => {
    expect(
      loadLogSettings({
        APP_ENV: "staging",
        LOG_LEVEL: "WARN",
        SERVICE_NAME: "web",
      }),
    ).toEqual({ env: "staging", level: "warn", service: "web", version: "0.1.0" });
  });

  it("follows NODE_ENV when APP_ENV is unset", () => {
    expect(loadLogSettings({ NODE_ENV: "production" }).env).toBe("production");
    expect(loadLogSettings({ NODE_ENV: "development" }).env).toBe("development");
  });

  it("fails on an unknown LOG_LEVEL", () => {
    expect(() => loadLogSettings({ LOG_LEVEL: "loud" })).toThrow(/LOG_LEVEL/);
  });

  it("fails on an unknown APP_ENV", () => {
    expect(() => loadLogSettings({ APP_ENV: "qa" })).toThrow(/APP_ENV/);
  });
});
