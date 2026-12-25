# Fullstack Docker

```bash
make docker-up
```

The root `compose.yaml` extends the API and web compose files and adds the database, migration, and BFF wiring. `web` receives
`API_URL=http://api:8080` so the BFF reaches the API over the Compose network.
The browser still uses same-origin `/api/auth/*` routes on port 3000.

`docker compose config` validates the merged files. `make docker-up` also merges
every `compose.override.*.yaml` in this directory; plain `docker compose up` does
not.

With the `observability` feature, `compose.override.observability.yaml` starts one
local Grafana (<http://localhost:3001>, development only) that receives the traces
and metrics of both apps. See `apps/api/docs/OBSERVABILITY.md`.

## In production

**Set `NEXT_PUBLIC_APP_URL` in the root `.env`** to the public `https://` address before you
build. It is fixed in the web image, and the default here is `http://localhost:3000`.

**Set `TRUSTED_PROXIES` in `apps/api/.env`** to the addresses that connect to the
API: your load balancer or proxy. The web server also counts: the API sees every browser request coming from it. Without it all signed-out visitors share one
rate limit. Steps: [apps/api/docs/API.md](../apps/api/docs/API.md#behind-a-load-balancer-or-proxy).
