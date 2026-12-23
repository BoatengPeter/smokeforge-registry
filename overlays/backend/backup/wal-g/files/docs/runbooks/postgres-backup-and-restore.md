# Runbook: PostgreSQL backup and restore

## The encryption key: read this first

> **If you lose `WALG_LIBSODIUM_KEY`, every backup is permanently unreadable.**
> Nobody can recover it: not the storage provider, not WAL-G. The server that
> holds the key is the same server you would be restoring after losing.

Before the first real data goes in:

1. Create the key once: `openssl rand -hex 32`.
2. Save it in **two places off this server**, for example the team password
   manager and a sealed copy with the business owner. Save the storage address
   and access keys beside it; a restore needs all of them.
3. Give at least two people access.
4. Prove the saved copy works: do a restore on another machine using only what
   you saved, not the server's `.env`. Repeat it in the quarterly drill.

Never commit the key, send it in chat or email, or keep it in the same bucket as
the backups.

### Changing the key

A new key cannot read old backups. Changing it starts a separate set:

1. Keep the old key, labelled with the dates it covers.
2. In `.env`, set the new key **and a new, empty `WALG_S3_PREFIX`**, so the two
   sets never mix.
3. `docker compose up -d`, then check that `backup-list` shows a new base backup.
4. Delete the old set and the old key only once you no longer need to restore to
   a date before the change.

If the key leaked, do the same at once, then delete the old set: whoever has the
key and the bucket can read the data.

## Conventions

Run every command from `deploy/postgres`, next to `compose.db.yml` and `.env`.
Set this once per shell:

```bash
export COMPOSE_FILE=compose.db.yml
```

Blocks marked `drill` are executed as written by the template's CI, which
archives to object storage, drops a table, and restores to just before the drop.

## How it works

| Piece | Holds | Bound |
| --- | --- | --- |
| WAL archive | Every change, pushed by `archive_command` | At most `archive_timeout` (60 s) of commits lost with the host |
| Base backup | A full copy, at start and nightly, newest seven kept | Restores reach back about seven days |

A restore is the newest base backup **before** the target time plus every WAL
segment up to it. Both are compressed and encrypted with `WALG_LIBSODIUM_KEY`.

## First deployment

1. `cp .env.example .env` and fill it in. Create and **save the encryption key**
   as described above. To build on another image than Debian bookworm, decide now:
   see [The PostgreSQL image](#the-postgresql-image).
2. Create the application network if it does not exist: `docker network create app`.
3. `docker compose up -d --build --wait`.
4. Run the health checks below.
5. Point the application's `DATABASE_URL` at host `db`.

## Health checks

Weekly, and after any incident:

<!-- drill:health -->
```bash
docker compose exec -T backup wal-g backup-list --detail
docker compose exec -T backup wal-g wal-show
docker compose exec -T db sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "SELECT archived_count, failed_count, last_archived_time FROM pg_stat_archiver"'
```

- The newest backup is under 26 hours old.
- `wal-show` reports `OK`. `LOST_SEGMENTS` is a gap recovery cannot cross: take
  a base backup at once.
- `failed_count` is not growing and `last_archived_time` is recent.

## Monitoring

`postgres-exporter` serves PostgreSQL's archiver statistics on port 9187 of
`APP_NETWORK`. The port is not published, and must not be: metrics need no login.
Three files in `deploy/observability` use them: a scrape target, four alert rules,
and a dashboard. They do nothing until something loads them:

- **In production,** have your collector or Prometheus join `APP_NETWORK`, scrape
  the target in `scrape-targets/postgres.yaml`, and load
  `rules/postgres-backup.yaml`.
- **Locally,** with the `observability` feature, set `APP_NETWORK` in `.env` to the
  application's Compose network (`docker network ls`, usually
  `<project directory>_default`). The local stack then finds the exporter.

| Alert | What to do |
| --- | --- |
| `PostgresDown` (page) | The exporter runs but cannot query PostgreSQL. `docker compose ps db` and `docker compose logs --tail 50 db`: the database is stopped, starting, out of connections, or its disk is full. If the application works, the exporter's login fails: `docker compose logs --tail 50 postgres-exporter` says so, and [its role](#the-exporters-database-role) needs its password set again. |
| `PostgresExporterDown` (page) | Nothing answers on port 9187, so no other alert here can fire. Check the database first, with `docker compose ps`, then `docker compose up -d postgres-exporter`. If it runs, the scraper cannot reach it: both must be on `APP_NETWORK`. |
| `PostgresWALArchiveFailing` (critical) | `docker compose logs --tail 50 db` shows the error from `wal-g`: usually expired credentials, a missing bucket, or no route to the storage. PostgreSQL keeps every segment and retries, so nothing is lost yet, but the disk is filling: check `df -h`. Never delete files from `pg_wal`. |
| `PostgresWALArchiveStale` (warning) | A database that takes writes archives every minute. If this one has been idle, run `SELECT pg_switch_wal()` after a write and see the age drop. If it does not, treat it as failing. |

PostgreSQL does not count every failure: when `wal-g` is missing or killed (exit
status above 125, for example out of memory), only the stale alert notices, an hour
later. A database that has never archived a segment reports no age at all, so check
the first deployment by hand.

A restart shorter than five minutes pages nobody. Silence `PostgresDown` and
`PostgresExporterDown` before a restore, which stops both services.

`PostgresExporterDown` needs a scraper that runs and has the target. Neither alert
notices a stopped collector, and none covers the nightly base backup: keep the weekly
checks above.

### The exporter's database role

The exporter logs in as `postgres_exporter`, never as the superuser. The role has
`pg_monitor`: it reads statistics and settings, and no application table. Its password
is `POSTGRES_EXPORTER_PASSWORD` in `.env`. `postgres-exporter-role.sql` creates the role
when PostgreSQL first starts on an empty volume, apart from the application's
migrations.

Run the file again:

- **to change the password:** put a new one in `.env` first (`openssl rand -hex 32`);
- **on a database that was created before this file existed;**
- **after restoring a backup older than the last change:** the restored role has the
  password of that time.

<!-- drill:exporter-role -->
```bash
docker compose exec -T -e POSTGRES_EXPORTER_PASSWORD="$(sed -n 's/^POSTGRES_EXPORTER_PASSWORD=//p' .env)" db \
  sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -f -' < postgres-exporter-role.sql
docker compose up -d --no-deps postgres-exporter
```

The database keeps running. Its container still holds the old value, which nothing
reads, so the next plain `docker compose up -d` recreates it: a restart of a few seconds.
Run that at a quiet moment.

## The PostgreSQL image

`POSTGRES_IMAGE` in `.env` is the image `docker compose up -d --build` adds WAL-G to. The
default is `postgres:17-bookworm`. Two rules limit the choice:

1. **It must be a glibc-based PostgreSQL 17 image**: Debian bookworm or trixie, Ubuntu, or
   a hardened image of your own built on them. WAL-G ships glibc binaries only, so on
   Alpine (musl) the build stops at `wal-g --version` and says so. For those images choose
   the other variant, `backup:pgbackrest`.
2. **A database stays with the C library it was created under.** PostgreSQL sorts text by
   the library's collation. Under another one, existing text indexes are silently wrong:
   queries miss rows, and unique indexes accept duplicates. Never point an image of the
   other family at an existing volume.

| Your PostgreSQL runs on | Variant |
| --- | --- |
| Debian or Ubuntu (glibc) | `backup:wal-g`, this one |
| Alpine (musl) | `backup:pgbackrest` |
| Nothing yet | `backup:wal-g`, unless you standardise on Alpine images |

To move an existing database between Alpine and glibc, dump and restore it, as
[below](#move-an-existing-database-here). Rebuilding its indexes with `REINDEX` before
anything uses the database is the only alternative, and it fails where duplicates already
got in.

A newer Debian or Ubuntu release (bookworm to trixie) is a smaller step of the same kind:
its glibc may sort differently. PostgreSQL then warns about a collation version mismatch.
Take a base backup, stop writes, switch, and in every database run:

```sql
REINDEX DATABASE app;
ALTER DATABASE app REFRESH COLLATION VERSION;
```

Rebuild with `docker compose up -d --build`; a restore needs an image of the same family as
the backup it reads.

## Restore to a point in time

For a bad deploy, an accidental `DROP` or `DELETE`, or a lost host. **Restore
into a new volume, never over the only copy.**

### 1. Pick the target

Find the moment just before the damage in the deploy history, audit log, or
database log, and write it in UTC. Recovery stops before the first transaction
committed after it.

```bash
export TARGET_TIME='2026-01-31 03:51:57+00'
export RESTORE_VOLUME=postgres-restore
# LATEST, or an older name from backup-list when the target precedes it.
export BACKUP=LATEST
```

### 2. Stop writes

Stop the API and any workers, so nothing writes to the damaged database.

### 3. Fetch the base backup into a new volume

<!-- drill:restore -->
```bash
docker volume create "$RESTORE_VOLUME"
docker compose run --rm --no-deps -T -e BACKUP="$BACKUP" -v "$RESTORE_VOLUME":/restore --entrypoint sh backup -s <<'EOF'
set -e
wal-g backup-fetch /restore "$BACKUP"
chown -R postgres:postgres /restore
chmod 700 /restore
EOF
```

### 4. Configure recovery

To recover everything after losing a host, leave out the `recovery_target_time`
line.

<!-- drill:restore -->
```bash
docker compose run --rm --no-deps -T -e TARGET_TIME="$TARGET_TIME" -v "$RESTORE_VOLUME":/restore --entrypoint sh backup -s <<'EOF'
set -e
cat >> /restore/postgresql.auto.conf <<CONF
restore_command = 'wal-g wal-fetch %f %p'
recovery_target_time = '$TARGET_TIME'
recovery_target_action = 'promote'
CONF
touch /restore/recovery.signal
chown postgres:postgres /restore/recovery.signal /restore/postgresql.auto.conf
EOF
```

### 5. Start on the restored volume

The server promotes itself onto a new timeline, so the old history is kept.

<!-- drill:restore -->
```bash
docker compose down
sed -i "s/^POSTGRES_VOLUME=.*/POSTGRES_VOLUME=$RESTORE_VOLUME/" .env
docker compose up -d --wait db
until docker compose exec -T db sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -Atc "SELECT pg_is_in_recovery()"' | grep -qx f; do sleep 2; done
```

If it does not finish, read `docker compose logs db`.

### 6. Verify and reopen

1. Check that the damage is gone and recent good rows are present.
2. Remove the recovery settings, so a later restart does not read them:

<!-- drill:restore -->
```bash
docker compose exec -T db sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "ALTER SYSTEM RESET restore_command" -c "ALTER SYSTEM RESET recovery_target_time" -c "ALTER SYSTEM RESET recovery_target_action"'
```

3. Start the backup service and the metrics exporter. The backup service takes a
   base backup at once, which the new timeline needs:

<!-- drill:restore -->
```bash
docker compose up -d backup postgres-exporter
```

4. Start the API and workers.
5. Keep the old volume for a few days before removing it.

## Restore one table

When the rest of the database has good writes since the damage:

1. Copy this directory, and in the copy's `.env` set a different `DB_PROJECT`
   and `POSTGRES_VOLUME`, and an `APP_NETWORK` the application does not use. Do
   steps 3 to 5 there, and do **not** start its `backup` service.
2. In the temporary database, move the table aside and dump it:

   ```bash
   docker compose exec -T db sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "CREATE SCHEMA recovered" -c "ALTER TABLE public.items SET SCHEMA recovered"'
   docker compose exec -T db sh -c 'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" -n recovered -Fc' > recovered.dump
   ```

3. Load it beside the live table and copy back what is missing:

   ```bash
   docker compose exec -T db sh -c 'pg_restore -U "$POSTGRES_USER" -d "$POSTGRES_DB" --no-owner' < recovered.dump
   ```

   ```sql
   BEGIN;
   INSERT INTO public.items SELECT * FROM recovered.items ON CONFLICT DO NOTHING;
   -- Check the counts before committing.
   COMMIT;
   DROP SCHEMA recovered CASCADE;
   ```

4. Remove the temporary project and its volume.

The temporary server archives to the same prefix on a new timeline. Set
`archive_mode=off` in the copy's `compose.db.yml` before starting it.

## Quarterly drill

A backup counts only once a restore from it has worked. Restore to a few hours
ago in a temporary project, using the **saved copy** of the key, then record:

| Date | Fetch + replay + promotion (RTO) | Newest row vs target (RPO) | By |
| --- | --- | --- | --- |

## Move an existing database here

Never reuse an Alpine data directory: its text indexes are silently wrong under
glibc ([why](#the-postgresql-image)). Start this stack with an empty volume, stop writes, `pg_dump -Fc` from
the old database, `pg_restore` into the new one, compare row counts, then switch
`DATABASE_URL`. Keep the old database stopped for a week.

## Managed databases

On RDS, backups are automatic and a restore always creates a new instance:

```bash
aws rds restore-db-instance-to-point-in-time \
  --source-db-instance-identifier app \
  --target-db-instance-identifier app-restore \
  --restore-time 2026-01-31T03:51:57Z
```

Verify it, then repoint `DATABASE_URL`.
