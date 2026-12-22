#!/usr/bin/env bash
# Restore drill: archives to MinIO, drops a table, and restores to just before
# the drop with the commands in the generated runbook, executed as written. Also
# checks that the metrics exporter logs in as a pg_monitor role, and that
# POSTGRES_IMAGE picks the base image.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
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

"$CLI_BIN" new "$TMP/app" --registry "$ROOT" --kind backend --stack go/gin-flat \
  --name "Backup drill" --preset api-custom --feature database:postgres --feature observability \
  --feature backup:wal-g \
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
set_env WALG_S3_PREFIX s3://backups/postgres
set_env AWS_ACCESS_KEY_ID drill
set_env AWS_SECRET_ACCESS_KEY drill-secret
set_env AWS_ENDPOINT "http://$ID-minio:9000"
set_env WALG_LIBSODIUM_KEY "$(openssl rand -hex 32)"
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
check_config postgres:17-bookworm
sed 's|^POSTGRES_IMAGE=.*|POSTGRES_IMAGE=postgres:17-trixie|' .env >"$TMP/trixie.env"
check_config postgres:17-trixie --env-file "$TMP/trixie.env"
sed '/^POSTGRES_IMAGE=/d' .env >"$TMP/default.env"
check_config postgres:17-bookworm --env-file "$TMP/default.env"

# WAL-G does not run on Alpine: the build must stop, and say why. The pattern matches
# the output of the step, not BuildKit's echo of the command.
if docker build --progress=plain --build-arg POSTGRES_IMAGE=postgres:17-alpine . >"$TMP/alpine.log" 2>&1; then
  echo "The image built on Alpine, where wal-g cannot run." >&2
  exit 1
fi
if ! grep -Eq '^#[0-9]+ [0-9.]+ .*postgres:17-alpine.*glibc' "$TMP/alpine.log"; then
  tail -30 "$TMP/alpine.log" >&2
  echo "The Alpine build failed without naming the image and the glibc requirement." >&2
  exit 1
fi

sql() { docker compose exec -T db psql -U postgres -d app -v ON_ERROR_STOP=1 -Atc "$1"; }
runbook() {
  awk -v mark="<!-- drill:$1 -->" '$0 == mark {want = 1; next} want && /^```bash$/ {on = 1; want = 0; next} on && /^```$/ {on = 0} on' \
    ../../docs/runbooks/postgres-backup-and-restore.md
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

for _ in $(seq 60); do
  if docker compose logs backup 2>/dev/null | grep -q 'base backup done'; then break; fi
  sleep 1
done
docker compose logs backup | grep -q 'base backup done'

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
docker compose stop db
wait_for_pg_up 0 "while the database is stopped"
docker compose up -d --wait db

rows="$(sql 'SELECT string_agg(id::text, $$,$$ ORDER BY id) FROM items')"
if [[ "$rows" != "1,2" ]]; then
  echo "restored rows = $rows, want 1,2" >&2
  exit 1
fi

echo "PostgreSQL restore drill passed."
