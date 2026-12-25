# Documentation

Start here:

- [Architecture](ARCHITECTURE.md) — package boundaries, process lifecycle,
  dependency injection, and middleware order.
- [API contract and versioning](API.md) — OpenAPI, Swagger, and breaking-change
  rules.
- [Before you go live](../DEPLOYMENT.md) — what to do and check before the first
  real users.

Feature overlays add their own documents when selected:

- `AUTH.md` — users, JWT sessions, email flows, and Google OAuth.
- `TOTP.md` — two-factor enrollment, recovery codes, and login flow.
- `DATABASE.md` — PostgreSQL setup, migrations, pool settings, and readiness.
- `runbooks/postgres-backup-and-restore.md` — backups, the encryption key, and
  point-in-time restore.
- `CACHE.md` — Redis cache API, TTLs, fail-open behavior, and local/full Docker usage.
- `QUEUE.md` — RabbitMQ worker pool, retries, DLQ, and scheduler flow.
- `SCHEDULER.md` — optional Redis scheduler leadership and failover.
- `DEDUPE.md` — optional Redis job deduplication and its delivery guarantees.
- `COMPRESSION.md` — optional gzip job compression and safety limits.
- `ERROR_TRACKING.md` — Sentry setup, what is reported, and what an event holds.
- `DOCKER.md` — full-stack Compose and the local-API/Docker-database workflow.
- `CI.md` — GitHub Actions checks and integration-test notes.

The project root [README](../README.md) covers quick start, environment
variables, and commands. [CONTEXT](../CONTEXT.md) defines engineering rules and
the quality gate.
