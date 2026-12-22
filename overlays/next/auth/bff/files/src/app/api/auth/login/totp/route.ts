import { NextResponse } from "next/server";
import { z } from "zod";
import {
  apiError,
  apiPost,
  assertSameOrigin,
  authError,
  currentUser,
  parseTokens,
  readBody,
  setSession,
} from "@/lib/auth/bff";
import {
  challengeCookie,
  claimChallenge,
  clearChallenge,
  releaseChallenge,
} from "@/lib/auth/second-factor";

// A six-digit code or a recovery code, which the APIs issue in lower case.
const schema = z.object({
  code: z
    .string()
    .transform((value) => value.replace(/\s/g, "").toLowerCase())
    .pipe(z.string().regex(/^[a-z0-9]{6,16}$/)),
});

export async function POST(request: Request) {
  const originError = assertSameOrigin(request);
  if (originError) return originError;

  const challenge = await challengeCookie();
  if (!challenge) return expired();

  const parsed = schema.safeParse(await request.json().catch(() => null));
  if (!parsed.success) {
    return authError(422, "validation_failed", "Enter the 6-digit code or a recovery code.");
  }

  if (!claimChallenge(challenge)) return expired();

  const result = await signIn(challenge, parsed.data.code).catch(() => unavailable());
  if (result.status === 429) {
    // The API did not look at the code, so the same challenge can be tried again.
    releaseChallenge(challenge);
  } else {
    clearChallenge(result);
  }

  return result;
}

async function signIn(challenge: string, code: string): Promise<NextResponse> {
  const response = await apiPost("/api/v1/auth/login/totp", { challenge, code });

  if (response.status === 429) return rateLimited(response);

  // Go answers a wrong code with 401, Rust with 422.
  if (response.status === 401 || response.status === 422) {
    return authError(
      401,
      "invalid_code",
      "That code is wrong or has expired. Enter your password to try again.",
    );
  }

  const body = await readBody(response);
  if (!response.ok) return apiError(response, body);

  const tokens = parseTokens(body);
  const user = tokens && (await currentUser(tokens.access_token));
  if (!user) return unavailable();

  const result = NextResponse.json({ data: user });
  setSession(result, tokens);

  return result;
}

function expired(): NextResponse {
  const result = authError(
    401,
    "second_factor_expired",
    "Your sign-in has expired. Enter your password again.",
  );
  clearChallenge(result);

  return result;
}

function unavailable(): NextResponse {
  return authError(502, "auth_unavailable", "Sign-in is unavailable. Try again in a moment.");
}

function rateLimited(response: Response): NextResponse {
  const seconds = Number(response.headers.get("retry-after"));
  const known = Number.isInteger(seconds) && seconds > 0;
  const wait = known ? `${seconds} ${seconds === 1 ? "second" : "seconds"}` : "a moment";
  const result = authError(429, "rate_limited", `Too many attempts. Try again in ${wait}.`);
  if (known) result.headers.set("Retry-After", String(seconds));

  return result;
}
