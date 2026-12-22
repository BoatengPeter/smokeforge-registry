/** @jest-environment node */

import { POST } from "./route";

let challenge: string | undefined;

jest.mock("next/headers", () => ({
  cookies: async () => ({
    get: (name: string) =>
      name === "sf_challenge" && challenge ? { name, value: challenge } : undefined,
  }),
  headers: async () => new Headers({ "x-forwarded-for": "198.51.100.7" }),
}));

const api = jest.fn<Promise<Response>, [string, RequestInit]>();
const user = { id: "1", email: "ada@example.com" };
let attempt = 0;

function complete(code: unknown, headers?: HeadersInit) {
  return POST(
    new Request("http://localhost:3000/api/auth/login/totp", {
      method: "POST",
      headers,
      body: JSON.stringify({ code }),
    }),
  );
}

function acceptCode() {
  api
    .mockResolvedValueOnce(
      Response.json({ access_token: "access", refresh_token: "refresh", expires_in: 900 }),
    )
    .mockResolvedValueOnce(Response.json(user));
}

function problem(status: number, headers?: HeadersInit) {
  return Response.json({ title: "Problem", detail: "API detail" }, { status, headers });
}

function clearsChallenge(response: Response): boolean {
  return response.headers
    .getSetCookie()
    .some(
      (cookie) =>
        /^sf_challenge=;/.test(cookie) &&
        /Max-Age=0/i.test(cookie) &&
        /Path=\/api\/auth\/login(;|$)/i.test(cookie),
    );
}

beforeEach(() => {
  process.env.API_URL = "http://api.test";
  api.mockReset();
  global.fetch = api as unknown as typeof fetch;
  challenge = `challenge-${++attempt}`;
});

describe("POST /api/auth/login/totp", () => {
  it.each([
    ["a code", "123456", "123456"],
    ["a code typed with a space", " 123 456 ", "123456"],
    ["a recovery code", "a1b2c3d4e5", "a1b2c3d4e5"],
    ["a recovery code typed in capitals", "A1B2C3D4E5", "a1b2c3d4e5"],
  ])("signs in with %s and clears the challenge", async (_, typed, sent) => {
    acceptCode();

    const response = await complete(typed);

    const [url, init] = api.mock.calls[0];
    expect(url).toBe("http://api.test/api/v1/auth/login/totp");
    expect(JSON.parse(init.body as string)).toEqual({ challenge, code: sent });
    expect(new Headers(init.headers).get("x-forwarded-for")).toBe("198.51.100.7");
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ data: user });
    const cookies = response.headers.getSetCookie().join("\n");
    expect(cookies).toMatch(/^sf_access=access;.*HttpOnly/im);
    expect(cookies).toMatch(/^sf_refresh=refresh;.*HttpOnly/im);
    expect(clearsChallenge(response)).toBe(true);
  });

  // Go answers a wrong code with 401, Rust with 422.
  it.each([401, 422])("ends the attempt on a wrong code (API %i)", async (status) => {
    api.mockResolvedValueOnce(problem(status));

    const response = await complete("000000");

    expect(response.status).toBe(401);
    expect((await response.json()).error.code).toBe("invalid_code");
    expect(clearsChallenge(response)).toBe(true);
    expect(response.headers.getSetCookie()).toHaveLength(1);
  });

  it("refuses a missing or expired challenge without calling the API", async () => {
    challenge = undefined;

    const response = await complete("123456");

    expect(response.status).toBe(401);
    expect((await response.json()).error.code).toBe("second_factor_expired");
    expect(clearsChallenge(response)).toBe(true);
    expect(api).not.toHaveBeenCalled();
  });

  it.each(["success", "failure"])("refuses a challenge replayed after %s", async (outcome) => {
    if (outcome === "success") acceptCode();
    else api.mockResolvedValueOnce(problem(401));
    await complete("123456");
    const calls = api.mock.calls.length;

    const replay = await complete("654321");

    expect(replay.status).toBe(401);
    expect((await replay.json()).error.code).toBe("second_factor_expired");
    expect(api).toHaveBeenCalledTimes(calls);
  });

  it("keeps the challenge when the API refuses to check the code yet", async () => {
    api.mockResolvedValueOnce(problem(429, { "Retry-After": "12" }));

    const limited = await complete("123456");

    expect(limited.status).toBe(429);
    expect(limited.headers.get("retry-after")).toBe("12");
    expect((await limited.json()).error).toMatchObject({
      code: "rate_limited",
      message: expect.stringContaining("12 seconds"),
    });
    expect(limited.headers.getSetCookie()).toEqual([]);

    acceptCode();
    expect((await complete("123456")).status).toBe(200);
  });

  it.each([undefined, "", "12345", "123456\n<script>", "x".repeat(17)])(
    "rejects the malformed code %j and keeps the challenge",
    async (code) => {
      const response = await complete(code);

      expect(response.status).toBe(422);
      expect((await response.json()).error.code).toBe("validation_failed");
      expect(response.headers.getSetCookie()).toEqual([]);
      expect(api).not.toHaveBeenCalled();
    },
  );

  it("clears the challenge when the API is unreachable", async () => {
    api.mockRejectedValueOnce(new TypeError("fetch failed"));

    const response = await complete("123456");

    expect(response.status).toBe(502);
    expect((await response.json()).error.code).toBe("auth_unavailable");
    expect(clearsChallenge(response)).toBe(true);
  });

  it("rejects another origin before reading the challenge", async () => {
    const response = await complete("123456", { origin: "https://evil.example" });

    expect(response.status).toBe(403);
    expect(api).not.toHaveBeenCalled();
  });
});
