# Database

PostgreSQL uses SQLx with a bounded pool and embedded migrations.

```bash
make db-up
make db-migrate
make db-down
```

`make db-migrate` runs `cargo run --bin migrate`. The API does not migrate on
startup. `Database` implements the readiness check used by `/readyz`.

Queries use SQLx compile-time macros. The checked offline metadata lives in
`.sqlx/`, so `cargo build` never needs a live database. Regenerate it after
changing a query or migration:

```bash
cargo sqlx prepare
```

Database tests run when `TEST_DATABASE_URL` is set; otherwise they skip:

```bash
TEST_DATABASE_URL=postgres://postgres:postgres@localhost:5432/app make test
```

## Timeouts

`DATABASE_STATEMENT_TIMEOUT_SECONDS` and `DATABASE_LOCK_TIMEOUT_SECONDS` apply to the
API's pool. They are a backstop for work that escaped its request, so the
statement timeout must be at least `LONG_REQUEST_TIMEOUT_SECONDS`. Migrations use
their own connection without them.

## Migrations with several replicas

Migrators take turns by polling an advisory lock, so any number may start at
once, and a migration may use `CREATE INDEX CONCURRENTLY`
(start the file with `-- no-transaction`). A feature added later may bring a
lower-numbered migration; it is applied too.

## Backups

The database in `compose.db.yaml` is for development and has no backups. To host
PostgreSQL yourself, add them with `smokeforge add backup:wal-g`, or, when it runs on an
Alpine image, `smokeforge add backup:pgbackrest`. Choose before the first real data: a
database stays with the C library (glibc or musl) it was created under.

## Telemetry

With the `observability` feature these calls are traced. [OBSERVABILITY.md](OBSERVABILITY.md)
lists the spans, attributes, and metrics under "PostgreSQL".
