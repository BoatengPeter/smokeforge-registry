import { describe, expect, it } from "vitest";

import { releaseApiUrl, resolveApiUrl } from "../../src/main/infra/api-url";

describe("releaseApiUrl", () => {
  it("accepts a public address", () => {
    expect(releaseApiUrl("https://api.example.com")).toBe("https://api.example.com");
    expect(releaseApiUrl(" http://192.168.1.20:8080 ")).toBe("http://192.168.1.20:8080");
  });

  it.each([
    undefined,
    "",
    "api.example.com",
    "ftp://api.example.com",
    "http://localhost:8080",
    "http://app.localhost",
    "http://127.0.0.1:8080",
    "http://[::1]:8080",
    "http://0.0.0.0:8080",
  ])("refuses %s and names the setting", (value) => {
    expect(() => releaseApiUrl(value)).toThrow("DESKTOP_API_URL");
  });

  it("lets an app without an API say so", () => {
    expect(new URL(releaseApiUrl("none")).hostname).toBe("api.invalid");
  });
});

describe("resolveApiUrl", () => {
  it("falls back to this computer in development only", () => {
    expect(resolveApiUrl(undefined, "", false)).toBe("http://localhost:8080");
    expect(() => resolveApiUrl(undefined, "", true)).toThrow("DESKTOP_API_URL");
    expect(() => resolveApiUrl(undefined, "http://localhost:8080", true)).toThrow("DESKTOP_API_URL");
  });

  it("prefers the environment of the running app to the built-in address", () => {
    const built = "https://api.example.com";

    expect(resolveApiUrl(undefined, built, true)).toBe(built);
    expect(resolveApiUrl("  ", built, true)).toBe(built);
    expect(resolveApiUrl("https://staging.example.com", built, true)).toBe("https://staging.example.com");
    expect(resolveApiUrl(undefined, built, false)).toBe(built);
  });
});
