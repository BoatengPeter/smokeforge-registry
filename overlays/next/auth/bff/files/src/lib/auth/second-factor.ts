import "server-only";

import { createHash } from "node:crypto";
import { cookies } from "next/headers";
import type { NextResponse } from "next/server";
import { z } from "zod";

const CHALLENGE_COOKIE = "sf_challenge";
const MAX_AGE_LIMIT = 10 * 60;
const MAX_USED = 10_000;

// Go and Rust answer a password login that needs a second factor with this body.
const challengeSchema = z.object({
  challenge: z.string().min(1),
  expires_in: z.number().positive(),
});

export type Challenge = z.infer<typeof challengeSchema>;

export function parseChallenge(body: unknown): Challenge | null {
  return challengeSchema.safeParse(body).data ?? null;
}

// Secure even in development: browsers accept it on http://localhost. The path
// covers only the sign-in routes.
function cookieOptions(maxAge: number) {
  return {
    httpOnly: true,
    secure: true,
    sameSite: "strict" as const,
    path: "/api/auth/login",
    maxAge,
  };
}

export function setChallenge(response: NextResponse, challenge: Challenge): void {
  response.cookies.set(
    CHALLENGE_COOKIE,
    challenge.challenge,
    cookieOptions(Math.min(Math.floor(challenge.expires_in), MAX_AGE_LIMIT)),
  );
}

export function clearChallenge(response: NextResponse): void {
  response.cookies.set(CHALLENGE_COOKIE, "", cookieOptions(0));
}

export async function challengeCookie(): Promise<string | undefined> {
  return (await cookies()).get(CHALLENGE_COOKIE)?.value;
}

// Clearing the cookie does not stop someone who copied it. The API refuses a
// challenge that was used before; this process also remembers the ones it has used,
// as hashes, and answers those without asking the API.
const used = new Map<string, number>();

function fingerprint(challenge: string): string {
  return createHash("sha256").update(challenge).digest("base64");
}

/** Marks a challenge as used. False when it was used before. */
export function claimChallenge(challenge: string): boolean {
  const now = Date.now();
  // Entries are in insertion order and live equally long, so the oldest is first.
  for (const [key, expiresAt] of used) {
    if (expiresAt > now && used.size < MAX_USED) break;
    used.delete(key);
  }

  const key = fingerprint(challenge);
  if (used.has(key)) return false;
  used.set(key, now + MAX_AGE_LIMIT * 1000);

  return true;
}

/** Makes a challenge usable again when the API did not check the code. */
export function releaseChallenge(challenge: string): void {
  used.delete(fingerprint(challenge));
}
