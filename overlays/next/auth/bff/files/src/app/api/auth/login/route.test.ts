/** @jest-environment node */

import { POST } from "./route";

jest.mock("next/headers", () => ({
  cookies: async () => ({ get: () => undefined }),
  headers: async () => new Headers(),
}));

const api = jest.fn<Promise<Response>, [string, RequestInit]>();

function login() {
  return POST(
    new Request("http://localhost:3000/api/auth/login", {
      method: "POST",
      body: JSON.stringify({ email: "ada@example.com", password: "correct horse battery" }),
    }),
  );
}

beforeEach(() => {
  process.env.API_URL = "http://api.test";
  api.mockReset();
  global.fetch = api as unknown as typeof fetch;
});

describe("POST /api/auth/login", () => {
  it("signs in with a password when no second factor is on", async () => {
    api
      .mockResolvedValueOnce(
        Response.json({ access_token: "access", refresh_token: "refresh", expires_in: 900 }),
      )
      .mockResolvedValueOnce(Response.json({ id: "1", email: "ada@example.com" }));

    const response = await login();

    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ data: { id: "1", email: "ada@example.com" } });
    expect(response.headers.getSetCookie().join()).toContain("sf_access=access");
  });

  it("asks for the second factor and keeps the challenge in a cookie scripts cannot read", async () => {
    api.mockResolvedValueOnce(
      Response.json({ challenge: "signed.challenge.token", expires_in: 300 }, { status: 202 }),
    );

    const response = await login();
    const body = await response.text();
    const cookies = response.headers.getSetCookie();

    expect(response.status).toBe(202);
    expect(JSON.parse(body)).toEqual({
      data: { status: "second_factor_required", expires_in: 300 },
    });
    expect(body).not.toContain("signed.challenge.token");
    expect(cookies).toHaveLength(1);
    expect(cookies[0]).toMatch(/^sf_challenge=signed\.challenge\.token;/);
    expect(cookies[0]).toMatch(/; HttpOnly/i);
    expect(cookies[0]).toMatch(/; Secure/i);
    expect(cookies[0]).toMatch(/; SameSite=strict/i);
    expect(cookies[0]).toMatch(/; Max-Age=300(;|$)/i);
    expect(cookies[0]).toMatch(/; Path=\/api\/auth\/login(;|$)/i);
  });

  it("reports an answer that is neither a session nor a challenge", async () => {
    api.mockResolvedValueOnce(Response.json({}, { status: 202 }));

    const response = await login();

    expect(response.status).toBe(502);
    expect((await response.json()).error.code).toBe("auth_unavailable");
    expect(response.headers.getSetCookie()).toEqual([]);
  });
});
