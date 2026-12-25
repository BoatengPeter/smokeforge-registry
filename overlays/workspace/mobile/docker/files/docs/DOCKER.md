# Docker

The API owns its Dockerfile and compose files. Mobile clients are installed
through their native toolchains and are not containerized.

Use the API's compose files directly, or run the API locally with `make api-dev`.

## In production

**Set `TRUSTED_PROXIES` in `apps/api/.env`** to the addresses that connect to the
API: your load balancer or proxy. Without it all signed-out visitors share one
rate limit. Steps: [apps/api/docs/API.md](../apps/api/docs/API.md#behind-a-load-balancer-or-proxy).
