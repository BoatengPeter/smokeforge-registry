#!/usr/bin/env bash
# Restore drill: archives to MinIO, drops a table, and restores to just before
# the drop with the commands in the generated runbook, executed as written.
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
  --name "Backup drill" --preset api-custom --feature database:postgres --feature backup:wal-g \
  --var module_path=example.com/verify/backup --var http_port=8080 --no-input --no-git
cd "$TMP/app/deploy/postgres"
trap cleanup EXIT

docker network create "$ID" >/dev/null
# The images the media overlay pins.
minio="$(grep -ho 'cgr.dev/chainguard/minio:.*' "$ROOT/overlays/backend/go/media/minio/files/compose.media.yaml")"
client="$(grep -ho 'cgr.dev/chainguard/minio-client:.*' "$ROOT/overlays/backend/go/media/minio/files/compose.media.yaml")"
docker run -d --name "$ID-minio" --network "$ID" \
  -e MINIO_ROOT_USER=drill -e MINIO_ROOT_PASSWORD=drill-secret "$minio" server /data >/dev/null
docker run --rm --network "$ID" -e "MC_HOST_local=http://drill:drill-secret@$ID-minio:9000" \
  "$client" mb --ignore-existing local/backups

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

sql() { docker compose exec -T db psql -U postgres -d app -v ON_ERROR_STOP=1 -Atc "$1"; }
runbook() {
  awk -v mark="<!-- drill:$1 -->" '$0 == mark {want = 1; next} want && /^```bash$/ {on = 1; want = 0; next} on && /^```$/ {on = 0} on' \
    ../../docs/runbooks/postgres-backup-and-restore.md
}

docker compose up -d --build --wait db
sql "CREATE TABLE items (id int PRIMARY KEY); INSERT INTO items VALUES (1)"
docker compose up -d backup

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

rows="$(sql 'SELECT string_agg(id::text, $$,$$ ORDER BY id) FROM items')"
if [[ "$rows" != "1,2" ]]; then
  echo "restored rows = $rows, want 1,2" >&2
  exit 1
fi

echo "PostgreSQL restore drill passed."
