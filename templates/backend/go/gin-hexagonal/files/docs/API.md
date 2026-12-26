# API contract and versioning

The API contract is spec-first.

- Public business endpoints live under `/api/v1`.
- `/healthz` and `/readyz` remain unversioned operational probes.
- `internal/swagger/openapi.yaml` is the base contract.
- Generated server interfaces live in `internal/httpapi/api.gen.go`.
- Feature packages own their OpenAPI documents and register routes through
  `httpapi.Registrar`; `internal/swagger` merges them at startup.
- Swagger UI is served at `/docs`; the merged document at `/openapi.json`.

## Changing the API

1. Edit `internal/swagger/openapi.yaml` or the owning feature contract.
2. Run `make generate`.
3. Implement the generated handler interface.
4. Run `make ci`.

Do not hand-write request/response types that duplicate the contract, and do not
add Swagger annotations to handlers. The OpenAPI YAML is the source of truth.

## Breaking changes

Additive fields and endpoints stay in `v1`. Breaking request/response or
semantic changes require a new `/api/v2` prefix and a parallel contract.

## Search engines

Every response sends `X-Robots-Tag: noindex, nofollow`, errors and `/docs` included, so
search engines list nothing of the API.

## Errors

Every error is `application/problem+json` (RFC 9457) with `type`, `title`,
`status`, `code`, `detail`, `instance`, and `request_id`. Clients branch on
`code`, never on `title` or `detail`. The Go and Rust APIs share this table.

| Status | Code | When |
| --- | --- | --- |
| 400 | `invalid_request` | Malformed JSON, wrong types, or bad parameters |
| 400 | `unknown_field` | An undeclared JSON field, in reject mode |
| 401 | `unauthorized` | No valid token |
| 403 | `forbidden` | Signed in but not allowed |
| 404 | `not_found` | |
| 405 | `method_not_allowed` | With an `Allow` header |
| 409 | `conflict`, `idempotency_in_progress` | State conflict, or the first request with the key is still running; features add their own 409 codes |
| 413 | `request_too_large` | Over the route's cap, declared or cut off mid-read |
| 422 | `validation_failed`, `idempotency_key_reused` | Well-formed but invalid, or a key reused for another request |
| 428 | `version_required` | `If-Match` is missing |
| 429 | `rate_limited` | With `Retry-After` and `RateLimit-*` |
| 500 | `internal_error` | |
| 502 | `bad_gateway` | An upstream returned garbage |
| 503 | `service_unavailable`, `not_ready` | A dependency is down |
| 504 | `request_timeout` | The request's own time budget ran out |

## Limits

Routes are named by pattern, for example `/api/v1/reports/:id/export`.

- **Time.** `WRITE_TIMEOUT` > `LONG_REQUEST_TIMEOUT` >= `REQUEST_TIMEOUT`, checked at startup. Keep
  the reverse proxy's timeout longer still, so clients get the 504 and not a
  dropped connection. List slow routes in `LONG_REQUEST_ROUTES`. Routes in
  `STREAMING_ROUTES` have no deadline and need a heartbeat.
- **Size.** `MAX_BODY_BYTES` everywhere, `MAX_UPLOAD_BYTES` for `UPLOAD_ROUTES`.
- **Unknown fields.** `JSON_UNKNOWN_FIELDS=log` accepts them with a warning. Once
  the warnings stop, switch to `reject`.
- **Rate.** Signed-in callers are limited by identity and others by address.
  Writes and logins have a second, tighter limit; logins count per address and
  account. Health checks and `RATE_LIMIT_EXEMPT_ROUTES` are never limited.
  Limits are per process unless the Redis cache is selected, which shares them.
  If Redis fails, requests are allowed and a warning is logged.
- **Proxies.** Behind a load balancer you **must** set `TRUSTED_PROXIES`
  ([how](#behind-a-load-balancer-or-proxy)). Until then every signed-out client shares the
  proxy's address and one limit.

## Behind a load balancer or proxy

If anything sits between visitors and this API (a load balancer, nginx, Caddy,
Traefik, Cloudflare, or a Next.js server), set `TRUSTED_PROXIES`. While it is empty,
the API sees one address for everybody, and all signed-out visitors share one rate
limit. The API logs this warning once when it notices:

```text
requests arrive through a proxy but TRUSTED_PROXIES is not set
```

Set it to the addresses the **proxy connects from**, as IPs or CIDR ranges:

| In front of the API | `TRUSTED_PROXIES` |
| --- | --- |
| nginx or Caddy on the same machine | `127.0.0.1,::1` |
| A proxy or web app in the same Docker network | That network's subnet, from `docker network inspect <network>` |
| AWS ALB | The CIDR ranges of the load balancer's subnets |
| Cloudflare, then your proxy | Your proxy's address **and** Cloudflare's published ranges |

Rules:

- List every hop between the visitor and the API. The nearest address that is
  not listed is taken as the visitor.
- **Never use `0.0.0.0/0` or `::/0`.** Anyone could then claim any address and
  avoid the limits.
- Make the API reachable only through the proxy. Otherwise a caller inside a
  trusted range can invent addresses.
- The proxy must add `X-Forwarded-For`. nginx needs
  `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;`. Caddy, Traefik,
  and ALB do it by default.

[DEPLOYMENT.md](../DEPLOYMENT.md) says how to check it, with everything else to do
before going live.
