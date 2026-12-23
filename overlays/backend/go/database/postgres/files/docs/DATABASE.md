# Database

The PostgreSQL overlay adds a bounded pgx pool, embedded goose migrations, and a
migration command. Auth adds the `users` schema on top.

## Start and migrate

```bash
make install
make db-up
make db-migrate
make run
```

`make db-up` starts PostgreSQL from `compose.db.yaml`. `make db-migrate` runs
the embedded goose migrations through `cmd/migrate`. Migrations are compiled into
the binary from `internal/database/migrator/migrations` with `//go:embed`.

When auth is selected, `make db-seed` creates an opt-in verified demo user from
`SEED_USER_EMAIL` and `SEED_USER_PASSWORD`.

The default local connection string is:

```text
postgres://postgres:postgres@localhost:5432/app?sslmode=disable
```

Change `DATABASE_URL` and the compose credentials together when using another
database. The Compose host port is controlled by `POSTGRES_PORT`; when you
change it, update `DATABASE_URL` too.

The Docker overlay runs `migrate up` automatically in the full Compose stack.
For the local-API workflow above, run `make db-migrate` yourself before
starting the API.

## Schema changes

1. Add a new `NNNNN_name.sql` file under
   `internal/database/migrator/migrations`.
2. Add or update queries under the owning feature package.
3. Run `make generate` to regenerate sqlc code from `sqlc.yaml`.
4. Run `make db-migrate`.
5. Run `make ci`.

`sqlc.yaml` is generated at the project root when auth is selected.

## Readiness

The database implements the HTTP readiness contract, so `/readyz` returns 503
while PostgreSQL is unreachable.

## Pool and retries

The pool reads `DATABASE_MAX_CONNS`, `DATABASE_MIN_CONNS`,
`DATABASE_MAX_CONN_LIFETIME`, `DATABASE_MAX_CONN_IDLE_TIME`,
`DATABASE_HEALTH_CHECK_PERIOD`, `DATABASE_CONNECT_TIMEOUT`,
`DATABASE_CONNECT_RETRIES`, and `DATABASE_CONNECT_BACKOFF`.

## Timeouts

`DATABASE_STATEMENT_TIMEOUT` and `DATABASE_LOCK_TIMEOUT` apply to the
API's pool. They are a backstop for work that escaped its request, so the
statement timeout must be at least `LONG_REQUEST_TIMEOUT`. Migrations use
their own connection without them.

## Migrations with several replicas

Migrators take turns by polling an advisory lock, so any number may start at
once, and a migration may use `CREATE INDEX CONCURRENTLY`
(`-- +goose NO TRANSACTION`). A feature added later may bring a
lower-numbered migration; it is applied too.

## Backups

The database in `compose.db.yaml` is for development and has no backups. To host
PostgreSQL yourself, add them with `smokeforge add backup:wal-g`, or, when it runs on an
Alpine image, `smokeforge add backup:pgbackrest`. Choose before the first real data: a
database stays with the C library (glibc or musl) it was created under.

## Telemetry

With the `observability` feature these calls are traced. [OBSERVABILITY.md](OBSERVABILITY.md)
lists the spans, attributes, and metrics under "PostgreSQL".
