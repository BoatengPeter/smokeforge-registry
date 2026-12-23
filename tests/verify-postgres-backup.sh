#!/usr/bin/env bash
# Restore drill: archives to MinIO, drops a table, and restores to just before
# the drop with the commands in the generated runbook, executed as written. Also
# checks that the metrics exporter logs in as a pg_monitor role, that
# POSTGRES_IMAGE picks the base image, and that `smokeforge remove` undoes `add`.
#
# BACKUP_VARIANT picks the variant: wal-g (default) or pgbackrest.
# BACKUP_STEPS picks the steps: generate (needs no docker), drill. Default: both.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
VARIANT="${BACKUP_VARIANT:-wal-g}"
STEPS=" ${BACKUP_STEPS:-generate drill} "
case "$VARIANT" in
  # The base images: the default, another that works, and one the build must refuse,
  # with the word its message must contain.
  wal-g) base=postgres:17-bookworm other_base=postgres:17-trixie wrong_base=postgres:17-alpine requirement=glibc ;;
  pgbackrest) base=postgres:17-alpine3.25 other_base=postgres:17-alpine3.24 wrong_base=postgres:17-bookworm requirement=Alpine ;;
  *)
    echo "BACKUP_VARIANT: unknown variant $VARIANT" >&2
    exit 1
    ;;
esac
TMP="$(mktemp -d)"
ID="sf-drill-$$"
export COMPOSE_FILE=compose.db.yml DB_PROJECT="$ID" DB_IMAGE="$ID:latest"

cleanup() {
  status=$?
  if [[ "$status" -ne 0 ]]; then docker compose logs --tail 40 2>/dev/null || true; fi
  docker compose down -v >/dev/null 2>&1 || true
  docker rm -f "$ID-minio" >/dev/null 2>&1 || true
  docker volume rm "$ID-data" "$ID-restore" >/dev/null 2>&1 || true
  docker network rm "$ID" >/dev/null 2>&1 || true
  docker image rm "$DB_IMAGE" >/dev/null 2>&1 || true
  rm -rf "$TMP"
}

trap 'rm -rf "$TMP"' EXIT

# add then remove restores every file on every base, and the other variant of the
# feature is refused.
check_removable() {
  local stack="$1" name="${1//\//-}" other=wal-g variables=(--var module_path=example.com/verify/backup)
  if [[ "$stack" == rust/* ]]; then variables=(--var crate_name=verify_backup); fi
  if [[ "$VARIANT" == wal-g ]]; then other=pgbackrest; fi
  "$CLI_BIN" new "$TMP/$name" --registry "$ROOT" --kind backend --stack "$stack" --name "Backup" \
    --preset api-custom --feature database:postgres "${variables[@]}" --var http_port=8080 --no-input --no-git >/dev/null
  cp -a "$TMP/$name" "$TMP/$name-before"
  "$CLI_BIN" add "backup:$VARIANT" --registry "$ROOT" --project-dir "$TMP/$name" >/dev/null
  for file in deploy/postgres/{Dockerfile,compose.db.yml,.env.example,postgres-exporter-role.sql} \
    docs/runbooks/postgres-backup-and-restore.md; do
    if [[ ! -f "$TMP/$name/$file" ]]; then
      echo "$stack: backup:$VARIANT did not add $file" >&2
      return 1
    fi
  done
  if "$CLI_BIN" add "backup:$other" --registry "$ROOT" --project-dir "$TMP/$name" >"$TMP/$name.log" 2>&1; then
    echo "$stack: backup:$other was added beside backup:$VARIANT" >&2
    return 1
  fi
  "$CLI_BIN" remove "backup:$VARIANT" --registry "$ROOT" --project-dir "$TMP/$name" >/dev/null
  # Only the CLI's own backups in .smokeforge remain.
  diff -r --exclude=.smokeforge "$TMP/$name-before" "$TMP/$name"
  echo "$stack: backup:$VARIANT generates, and remove undoes add."
}
if [[ "$STEPS" == *" generate "* ]]; then
  for stack in go/gin-flat go/gin-layered go/gin-hexagonal go/gin-ddd rust/axum; do check_removable "$stack"; done
fi
if [[ "$STEPS" != *" drill "* ]]; then exit 0; fi

"$CLI_BIN" new "$TMP/app" --registry "$ROOT" --kind backend --stack go/gin-flat \
  --name "Backup drill" --preset api-custom --feature database:postgres --feature observability \
  --feature "backup:$VARIANT" \
  --var module_path=example.com/verify/backup --var http_port=8080 --no-input --no-git
cd "$TMP/app/deploy/postgres"
trap cleanup EXIT

docker network create "$ID" >/dev/null
# The images the media overlay pins.
minio="$(grep -ho 'cgr.dev/chainguard/minio:.*' "$ROOT/overlays/backend/go/media/minio/files/compose.media.yaml")"
client="$(grep -ho 'cgr.dev/chainguard/minio-client:.*' "$ROOT/overlays/backend/go/media/minio/files/compose.media.yaml")"
docker run -d --name "$ID-minio" --network "$ID" \
  -e MINIO_ROOT_USER=drill -e MINIO_ROOT_PASSWORD=drill-secret "$minio" server /data >/dev/null
# MinIO takes a moment to listen, longer on a busy machine.
for attempt in $(seq 20); do
  if docker run --rm --network "$ID" -e "MC_HOST_local=http://drill:drill-secret@$ID-minio:9000" \
    "$client" mb --ignore-existing local/backups; then break; fi
  if [[ "$attempt" == 20 ]]; then exit 1; fi
  sleep 1
done

cp .env.example .env
set_env() { sed -i "s|^$1=.*|$1=$2|" .env; }
set_env POSTGRES_PASSWORD drill
set_env POSTGRES_VOLUME "$ID-data"
set_env APP_NETWORK "$ID"
set_env AWS_ACCESS_KEY_ID drill
set_env AWS_SECRET_ACCESS_KEY drill-secret
set_env AWS_ENDPOINT "http://$ID-minio:9000"
if [[ "$VARIANT" == wal-g ]]; then
  set_env WALG_S3_PREFIX s3://backups/postgres
  set_env WALG_LIBSODIUM_KEY "$(openssl rand -hex 32)"
else
  set_env PGBACKREST_REPO1_S3_BUCKET backups
  set_env PGBACKREST_REPO1_CIPHER_PASS "$(openssl rand -hex 32)"
fi
set_env POSTGRES_EXPORTER_PASSWORD drill-exporter

# POSTGRES_IMAGE in .env picks the base image, and the exporter gets no superuser
# credentials.
check_config() {
  docker compose "${@:2}" config --format json | python3 -c '
import json, sys
services = json.load(sys.stdin)["services"]
base = services["db"]["build"].get("args", {}).get("POSTGRES_IMAGE")
assert base == sys.argv[1], f"POSTGRES_IMAGE is {base}, want {sys.argv[1]}"
exporter = services["postgres-exporter"]["environment"]
assert exporter["DATA_SOURCE_USER"] == "postgres_exporter", exporter["DATA_SOURCE_USER"]
assert exporter["DATA_SOURCE_PASS"] == "drill-exporter", "the exporter has the wrong password"
assert not {"postgres", "drill"} & set(exporter.values()), "the exporter has superuser credentials"' "$1"
}
check_config "$base"
sed "s|^POSTGRES_IMAGE=.*|POSTGRES_IMAGE=$other_base|" .env >"$TMP/other.env"
check_config "$other_base" --env-file "$TMP/other.env"
sed '/^POSTGRES_IMAGE=/d' .env >"$TMP/default.env"
check_config "$base" --env-file "$TMP/default.env"

# WAL-G does not run on Alpine, and pgBackRest comes from Alpine's packages: on the
# wrong base the build must stop, and say why. The pattern matches the output of the
# step, not BuildKit's echo of the command.
if docker build --progress=plain --build-arg POSTGRES_IMAGE="$wrong_base" . >"$TMP/wrong.log" 2>&1; then
  echo "The image built on $wrong_base, which $VARIANT does not support." >&2
  exit 1
fi
if ! grep -Eq "^#[0-9]+ [0-9.]+ .*$wrong_base.*$requirement" "$TMP/wrong.log"; then
  tail -30 "$TMP/wrong.log" >&2
  echo "The build on $wrong_base failed without naming the image and the $requirement requirement." >&2
  exit 1
fi

sql() { docker compose exec -T db psql -U postgres -d app -v ON_ERROR_STOP=1 -Atc "$1"; }
# runbook NAME prints the commands of the runbook's blocks marked drill:NAME.
runbook() {
  local file=../../docs/runbooks/postgres-backup-and-restore.md
  if ! grep -qxF "<!-- drill:$1 -->" "$file"; then
    echo "echo 'the runbook has no block drill:$1' >&2; exit 1"
    return
  fi
  awk -v mark="<!-- drill:$1 -->" '$0 == mark {want = 1; next} want && /^```bash$/ {on = 1; want = 0; next} on && /^```$/ {on = 0} on' "$file"
}

docker compose up -d --build --wait db
sql "CREATE TABLE items (id int PRIMARY KEY); INSERT INTO items VALUES (1)"
docker compose up -d backup postgres-exporter

# The metrics the backup alerts and dashboard read.
metric() {
  docker compose exec -T postgres-exporter wget -qO- http://127.0.0.1:9187/metrics |
    awk -v name="$1" '$1 ~ "^" name "({|$)" {print $2; found = 1} END {exit !found}'
}
archiver_metric() { metric "pg_stat_archiver_$1"; }
wait_for_pg_up() {
  for _ in $(seq 60); do
    if [[ "$(metric pg_up)" == "$1" ]] 2>/dev/null; then return; fi
    sleep 1
  done
  echo "pg_up = $(metric pg_up), want $1 $2" >&2
  exit 1
}
for _ in $(seq 60); do
  if [[ "$(archiver_metric archived_count)" -gt 0 ]] 2>/dev/null; then break; fi
  sleep 1
done
archived="$(archiver_metric archived_count)" failed="$(archiver_metric failed_count)" age="$(archiver_metric last_archive_age)"
if ! awk -v archived="$archived" -v failed="$failed" -v age="$age" \
  'BEGIN {exit !(archived > 0 && failed == 0 && age >= 0 && age < 3600)}'; then
  echo "archiver metrics: archived=$archived failed=$failed age=$age, want archived > 0, failed 0, age under 3600" >&2
  exit 1
fi

# The role the exporter logs in as has pg_monitor and no other power.
role="$(sql "SELECT rolsuper, rolcreaterole, rolcreatedb, rolreplication, rolbypassrls,
    (SELECT string_agg(roleid::regrole::text, ',') FROM pg_auth_members WHERE member = pg_roles.oid)
  FROM pg_roles WHERE rolname = 'postgres_exporter'")"
if [[ "$role" != "f|f|f|f|f|pg_monitor" ]]; then
  echo "postgres_exporter role: $role, want pg_monitor and nothing else" >&2
  exit 1
fi

# Rotating the password as the runbook says: the old one stops working, the new one works.
set_env POSTGRES_EXPORTER_PASSWORD drill-rotated
bash -euo pipefail -c "$(runbook exporter-role)"
wait_for_pg_up 1 "after rotating the exporter's password"
# Over the network address: the image trusts connections from localhost.
login() {
  docker compose exec -T -e PGPASSWORD="$1" db sh -c 'psql -h "$(hostname)" -U postgres_exporter -d app -Atc "SELECT 1"'
}
[[ "$(login drill-rotated)" == 1 ]]
if login drill-exporter >/dev/null 2>&1; then
  echo "The exporter's old password still works." >&2
  exit 1
fi

wait_for_backup() {
  for _ in $(seq 90); do
    if docker compose logs backup 2>/dev/null | grep -q 'base backup done'; then return; fi
    sleep 1
  done
  echo "no base backup $1" >&2
  exit 1
}
wait_for_backup "at the start"

sql "INSERT INTO items VALUES (2)"
bash -euo pipefail -c "$(runbook health)"

TARGET_TIME="$(sql 'SELECT clock_timestamp()')"
export TARGET_TIME BACKUP=LATEST RESTORE_VOLUME="$ID-restore"
sleep 1
sql "DROP TABLE items"
sql "SELECT pg_switch_wal()" >/dev/null
for _ in $(seq 30); do
  if [[ "$(sql "SELECT last_archived_time > '$TARGET_TIME' FROM pg_stat_archiver")" == t ]]; then break; fi
  sleep 1
done

bash -euo pipefail -c "$(runbook restore)"

# The restored role logs in again, and PostgresDown has a signal when it cannot.
wait_for_pg_up 1 "after the restore"
# Stopping the database would abort the backup that follows a restore.
wait_for_backup "after the restore"
docker compose stop db
wait_for_pg_up 0 "while the database is stopped"
docker compose up -d --wait db

rows="$(sql 'SELECT string_agg(id::text, $$,$$ ORDER BY id) FROM items')"
if [[ "$rows" != "1,2" ]]; then
  echo "restored rows = $rows, want 1,2" >&2
  exit 1
fi

if [[ "$VARIANT" == pgbackrest ]]; then
  # backups TYPE counts the backups of a type in the encrypted repository.
  info() { docker compose exec -T backup pgbackrest info; }
  backups() { info | grep -c "^ *$1 backup: " || true; }
  info | grep -q 'cipher: aes-256-cbc'
  # The first backup is full, and the one after the restore only what changed.
  if [[ "$(backups full) $(backups diff)" != "1 1" ]]; then
    info >&2
    echo "want one full backup and one differential" >&2
    exit 1
  fi

  # A new key starts a new repository, on a running database and without a failed
  # attempt to archive, which would fire the critical alert.
  failures() { sql 'SELECT failed_count FROM pg_stat_archiver'; }
  failed="$(failures)"
  set_env PGBACKREST_REPO1_CIPHER_PASS "$(openssl rand -hex 32)"
  set_env PGBACKREST_REPO1_PATH /postgres-2
  bash -euo pipefail -c "$(runbook rotate-key)"
  wait_for_backup "with the new key"
  bash -euo pipefail -c "$(runbook health)"
  if [[ "$(backups full) $(backups diff)" != "1 0" || "$(failures)" != "$failed" ]]; then
    info >&2
    echo "after changing the key: want one full backup and $failed failures, got $(failures)" >&2
    exit 1
  fi
fi

echo "PostgreSQL restore drill passed: backup:$VARIANT."
