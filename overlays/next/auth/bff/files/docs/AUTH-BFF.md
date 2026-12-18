# Fullstack auth BFF

The API owns JWT issuance and refresh rotation. Next.js exposes a same-origin
BFF so browser code never handles raw tokens.

| Route | Purpose |
| --- | --- |
| `POST /api/auth/register` | Register, normalize Go/Rust response shapes, create session |
| `POST /api/auth/login` | Password login and cookie session |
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
    B->>N: GET /api/auth/me
    N->>A: GET /api/v1/auth/me (Bearer)
```

Cookies are `HttpOnly`, `SameSite=Lax`, `Secure` in production, and have no
JavaScript access. POST routes reject cross-origin browser requests when an
`Origin` header is present. `API_URL` is server-only and must point to the API;
never prefix it with `NEXT_PUBLIC_`.

## Visitor addresses and rate limits

The API sees every request coming from this web server. The BFF passes the
visitor's address on in `X-Forwarded-For`, and the API uses it only when its
`TRUSTED_PROXIES` includes the web server's address.

**Set it in production.** Otherwise all signed-out visitors share one rate limit,
and two-factor sign-in is limited to a few attempts a minute for the whole site.
The API's `docs/DEPLOYMENT.md` explains how. Put a proxy or load balancer in
front of the web server too, so visitors cannot invent their own address.
