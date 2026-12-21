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
    ).toEqual({
      env: "staging",
      level: "warn",
      service: "web",
      version: "0.1.0",
      logRequests: true,
      trustedProxies: [],
    });
  });

  it("reads LOG_REQUESTS and TRUSTED_PROXIES", () => {
    const settings = loadLogSettings({
      LOG_REQUESTS: "false",
      TRUSTED_PROXIES: " 10.0.0.0/8, 192.0.2.1 ,,2001:db8::/32",
    });

    expect(settings.logRequests).toBe(false);
    expect(settings.trustedProxies).toEqual(["10.0.0.0/8", "192.0.2.1", "2001:db8::/32"]);
  });

  it("fails on an invalid LOG_REQUESTS", () => {
    expect(() => loadLogSettings({ LOG_REQUESTS: "no" })).toThrow(/LOG_REQUESTS/);
  });

  it("fails on an invalid trusted proxy", () => {
    expect(() => loadLogSettings({ TRUSTED_PROXIES: "10.0.0.0/40" })).toThrow(/TRUSTED_PROXIES/);
    expect(() => loadLogSettings({ TRUSTED_PROXIES: "proxy.internal" })).toThrow(/TRUSTED_PROXIES/);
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
