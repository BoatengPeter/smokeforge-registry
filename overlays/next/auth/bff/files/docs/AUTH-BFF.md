# Fullstack auth BFF

The API owns JWT issuance and refresh rotation. Next.js exposes a same-origin
BFF so browser code never handles raw tokens.

| Route | Purpose |
| --- | --- |
| `POST /api/auth/register` | Register, normalize Go/Rust response shapes, create session |
| `POST /api/auth/login` | Password login and cookie session, or `202` when a second factor is needed |
| `POST /api/auth/login/totp` | Finish the login with a code or a recovery code |
| `POST /api/auth/refresh` | Rotate the refresh token |
| `POST /api/auth/logout` | Revoke the refresh session and clear cookies |
| `GET /api/auth/me` | Return the current user, refreshing once on 401 |

```mermaid
sequenceDiagram
    participant B as Browser
    participant N as Next BFF
    participant A as Go/Rust API
    B->>N: POST /api/auth/login
    N->>A: POST /api/v1/auth/login
    A-->>N: access + refresh tokens
    N-->>B: HttpOnly cookies + user
    opt Two-factor authentication is on
        A-->>N: 202 challenge (instead of tokens)
        N-->>B: 202 second_factor_required + HttpOnly challenge cookie
        B->>N: POST /api/auth/login/totp (code)
        N->>A: POST /api/v1/auth/login/totp (challenge + code)
        A-->>N: access + refresh tokens
        N-->>B: HttpOnly cookies + user, challenge cookie cleared
    end
    B->>N: GET /api/auth/me
    N->>A: GET /api/v1/auth/me (Bearer)
```

Session cookies are `HttpOnly`, `SameSite=Lax`, `Secure` in production, and have no
JavaScript access. POST routes reject cross-origin browser requests when an
`Origin` header is present. `API_URL` is server-only and must point to the API;
never prefix it with `NEXT_PUBLIC_`.

## Second factor

This applies when the API has the `totp` feature and the account has turned it on.

1. `POST /api/auth/login` answers `202` with
   `{ "data": { "status": "second_factor_required", "expires_in": 300 } }`. The
   sign-in screen switches to the code step.
2. `POST /api/auth/login/totp` takes `{ "code": "..." }`: the 6-digit code or a
   recovery code. On success it sets the same cookies as a password login.

The API's challenge never reaches browser JavaScript. It is in the `sf_challenge`
cookie: `HttpOnly`, `Secure`, `SameSite=Strict`, sent only to `/api/auth/login`,
and gone when the challenge expires. It is `Secure` in development too, which
browsers accept on `http://localhost`; Safari does not, so use HTTPS there.

| Answer | Meaning | Challenge |
| --- | --- | --- |
| `200` | Signed in | cleared |
| `401 invalid_code` | Wrong or expired code; start again with the password | cleared |
| `401 second_factor_expired` | No challenge, or one that was already used | cleared |
| `422 validation_failed` | Not shaped like a code; the API was not asked | kept |
| `429 rate_limited` | The API refused to check the code yet; see `Retry-After` | kept |
| `502 auth_unavailable` | The API did not answer as expected | cleared |

Each challenge is good for one checked code. The web server also remembers used
challenges, so a copied cookie cannot be replayed through it. That memory belongs
to one process: with several web servers, or by calling the API directly, a stolen
challenge still works until it expires (5 minutes), and only with a valid code.

## Visitor addresses and rate limits

The API sees every request coming from this web server. The BFF passes the
visitor's address on in `X-Forwarded-For`, and the API uses it only when its
`TRUSTED_PROXIES` includes the web server's address.

**Set it in production.** Otherwise all signed-out visitors share one rate limit,
and two-factor sign-in is limited to a few attempts a minute for the whole site.
The API's `docs/DEPLOYMENT.md` explains how. Put a proxy or load balancer in
front of the web server too, so visitors cannot invent their own address.
