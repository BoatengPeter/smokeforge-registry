# Fullstack Docker

```bash
make docker-up
# or: docker compose up --build
```

The root `compose.yaml` extends the API and web compose files and adds the database, migration, and BFF wiring. `web` receives
`API_URL=http://api:8080` so the BFF reaches the API over the Compose network.
The browser still uses same-origin `/api/auth/*` routes on port 3000.

`docker compose config` validates the merged files.

## In production

**Set `TRUSTED_PROXIES` in `apps/api/.env`** to the addresses that connect to the
API: your load balancer or proxy. The web server also counts: the API sees every browser request coming from it. Without it all signed-out visitors share one
rate limit. Steps: `apps/api/docs/DEPLOYMENT.md`.
