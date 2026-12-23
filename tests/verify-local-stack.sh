#!/usr/bin/env bash
# Runs generated apps against the grafana/otel-lgtm their own compose files
# start, and queries Tempo and Prometheus for what arrived (contract/local_stack.py).
# It is also the live demo: LOCAL_STACK_KEEP=1 leaves the last stack running and
# prints its Grafana address.
#
# LOCAL_STACK picks the stacks, separated by spaces, run one after another
# (default "go/gin-flat rust/axum next"). LOCAL_STACK_WORKDIR keeps the generated
# projects for a rerun; Docker must be able to mount it, which Docker Desktop
# refuses outside its shared folders. LOCAL_STACK_BUILDDIR puts the apps' builds
# somewhere else. Needs docker, python3, curl, SMOKEFORGE_BIN, and go,
# cargo, or node with pnpm for the stacks that run. The app runs as a process;
# its image is not built.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
read -ra STACKS <<<"${LOCAL_STACK:-go/gin-flat rust/axum next}"
TMP="${LOCAL_STACK_WORKDIR:-$(mktemp -d)}"
BUILD="${LOCAL_STACK_BUILDDIR:-$TMP/build}"
mkdir -p "$TMP" "$BUILD"
export GRAFANA_PORT="${GRAFANA_PORT:-13001}" OTLP_PORT="${OTLP_PORT:-14318}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$BUILD/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}" CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
APP_PORT="${LOCAL_STACK_APP_PORT:-18092}"
ID="sf-local-$$"

stop_stack() {
  if [[ -f "$TMP/db.env" ]]; then database down -v >/dev/null 2>&1 || true; fi
  docker ps -aq --filter "label=com.docker.compose.project=$ID" | xargs -r docker rm -fv >/dev/null 2>&1 || true
  docker volume ls -q --filter "label=com.docker.compose.project=$ID" | xargs -r docker volume rm >/dev/null 2>&1 || true
  docker network ls -q --filter "label=com.docker.compose.project=$ID" | xargs -r docker network rm >/dev/null 2>&1 || true
  docker network rm "$ID-db" >/dev/null 2>&1 || true
}
finish() {
  status=$?
  if [[ $status -eq 0 && -n "${LOCAL_STACK_KEEP:-}" ]]; then
    echo "Grafana: http://127.0.0.1:$GRAFANA_PORT  (remove with: docker compose -p $ID down -v)"
    return
  fi
  if [[ $status -ne 0 ]]; then tail -n 20 "$TMP"/*.log >&2 || true; fi
  stop_stack
  [[ -n "${LOCAL_STACK_WORKDIR:-}" ]] || rm -rf "$TMP"
}
trap finish EXIT

# generate DIRECTORY ARGUMENT... renders a project, or reuses the one in the workdir.
generate() {
  local name="$1"
  shift
  if [[ -d "$name" ]]; then return; fi
  "$CLI_BIN" new "$name" --registry "$ROOT" --name "Local stack" "$@" --no-input --no-git >"$TMP/${name##*/}.log" 2>&1
}

# compose DIRECTORY ARGUMENT... merges the files `make docker-up` merges.
compose() {
  local directory="$1" file
  local -a files=(-f "$1/compose.yaml")
  shift
  for file in "$directory"/compose.override.yaml "$directory"/compose.override.*.yaml; do
    if [[ -f "$file" ]]; then files+=(-f "$file"); fi
  done
  docker compose -p "$ID" "${files[@]}" "$@"
}

# The merged compose file sends the named services' telemetry to one pinned
# otel-lgtm, whose ports are reachable from this machine only.
check_compose() {
  local directory="$1"
  shift
  grep -q 'COMPOSE_FILES' "$directory/Makefile"
  compose "$directory" config --format json | python3 -c '
import json, re, sys
services = json.load(sys.stdin)["services"]
lgtm = services["otel-lgtm"]
assert re.fullmatch(r"grafana/otel-lgtm:\d+\.\d+\.\d+", lgtm["image"]), lgtm["image"]
assert all(p.get("host_ip") == "127.0.0.1" for p in lgtm["ports"]), lgtm["ports"]
for name in sys.argv[1:]:
    endpoint = services[name]["environment"]["OTEL_EXPORTER_OTLP_ENDPOINT"]
    assert endpoint == "http://otel-lgtm:4318", (name, endpoint)' "$@"
}

# The PostgreSQL of the project's backup variant, from its own compose file
# (DATABASE_FILE, which stop_stack still needs when the next stack begins). The
# stand-in image has neither wal-g nor pgbackrest, so a script takes their place: it
# archives one segment, then fails with exit status 1, as they do when the bucket is
# unreachable.
database() {
  docker compose -p "$ID-db" --env-file "$TMP/db.env" -f "$DATABASE_FILE" "$@"
}
fake_archiver() {
  database exec -T db sh -c "for tool in wal-g pgbackrest; do
    printf '#!/bin/sh\nexit $1\n' >/usr/local/bin/\$tool && chmod +x /usr/local/bin/\$tool
  done"
}
switch_wal() {
  database exec -T db psql -U postgres -d app -qc 'CREATE TABLE IF NOT EXISTS archived (id int)' \
    -c 'INSERT INTO archived VALUES (1)' -c 'SELECT pg_switch_wal()' >/dev/null
}
start_database() {
  DATABASE_FILE="$TMP/$name/deploy/postgres/compose.db.yml"
  cat >"$TMP/db.env" <<ENV
POSTGRES_USER=postgres
POSTGRES_PASSWORD=local-stack
POSTGRES_EXPORTER_PASSWORD=local-stack-exporter
POSTGRES_DB=app
POSTGRES_VOLUME=$ID-db
APP_NETWORK=$ID-db
DB_IMAGE=postgres:17-alpine
WALG_S3_PREFIX=s3://unused
AWS_ACCESS_KEY_ID=unused
AWS_SECRET_ACCESS_KEY=unused
WALG_LIBSODIUM_KEY=unused
PGBACKREST_REPO1_S3_BUCKET=unused
PGBACKREST_REPO1_CIPHER_PASS=unused
ENV
  docker network create "$ID-db" >/dev/null
  docker network connect "$ID-db" "$(compose "$TMP/$name" ps -q otel-lgtm)"
  database up -d --quiet-pull --no-build --wait db postgres-exporter
  fake_archiver 0
  switch_wal
  for _ in $(seq 60); do
    if [[ "$(database exec -T db psql -U postgres -d app -Atc 'SELECT archived_count > 0 FROM pg_stat_archiver')" == t ]]; then break; fi
    sleep 1
  done
  fake_archiver 1
  switch_wal
}

# check PROJECT SERVICE ARGUMENT... -- COMMAND...
check() {
  local name="$1" service="$2"
  shift 2
  local -a arguments=()
  while [[ "$1" != -- ]]; do arguments+=("$1"); shift; done
  python3 "$ROOT/tests/contract/local_stack.py" --service "$service" --app "$BUILD/$name-app" "${arguments[@]}" \
    "$TMP/$name" "http://127.0.0.1:$GRAFANA_PORT" "http://127.0.0.1:$OTLP_PORT" "$APP_PORT" "$@"
}

# In a fullstack project, one backend serves both apps.
generate "$TMP/fullstack" --kind fullstack --backend go/gin-layered --frontend next --preset fullstack-api \
  --feature observability --var module_path=example.com/verify/localstack --var package_manager=pnpm
check_compose "$TMP/fullstack" api web

for STACK in "${STACKS[@]}"; do
  name="${STACK%%/*}"
  stop_stack
  case "$STACK" in
    go/*)
      generate "$TMP/go" --kind backend --stack "$STACK" --preset api-custom --feature database:postgres \
        --feature backup:wal-g --feature queue:rabbitmq --feature docker --feature observability \
        --var module_path=example.com/verify/localstack --var http_port=8080
      check_compose "$TMP/go" api worker scheduler
      # The app that runs has no database, so only the exporter needs one.
      generate "$BUILD/go-app" --kind backend --stack "$STACK" --preset api-custom --feature observability \
        --var module_path=example.com/verify/localstack --var http_port=8080
      (cd "$BUILD/go-app" && export GOWORK=off && go mod tidy && go build -o serve ./cmd/api) >"$TMP/go-build.log" 2>&1 &
      ;;
    rust/axum)
      generate "$TMP/rust" --kind backend --stack "$STACK" --preset api-custom --feature database:postgres \
        --feature backup:pgbackrest --feature queue:rabbitmq --feature docker --feature observability \
        --var crate_name=local_stack --var http_port=8080
      check_compose "$TMP/rust" api worker scheduler
      generate "$BUILD/rust-app" --kind backend --stack "$STACK" --preset api-custom --feature observability \
        --var crate_name=local_stack --var http_port=8080
      (cd "$BUILD/rust-app" && cargo build --bin local_stack && cp "$CARGO_TARGET_DIR/debug/local_stack" serve) \
        >"$TMP/rust-build.log" 2>&1 &
      ;;
    next)
      generate "$TMP/next" --kind frontend --stack next --preset frontend --feature docker --feature observability \
        --var package_manager=pnpm
      check_compose "$TMP/next" web
      generate "$BUILD/next-app" --kind frontend --stack next --preset frontend --feature observability \
        --var package_manager=pnpm
      printf '#!/bin/sh\nexec node .next/standalone/server.js\n' >"$BUILD/next-app/serve"
      chmod +x "$BUILD/next-app/serve"
      (cd "$BUILD/next-app" && pnpm install --prefer-offline --no-frozen-lockfile && pnpm build) >"$TMP/next-build.log" 2>&1 &
      ;;
    *)
      echo "LOCAL_STACK: unsupported stack $STACK" >&2
      exit 1
      ;;
  esac
  build=$!
  compose "$TMP/$name" up -d --quiet-pull --wait --no-deps otel-lgtm
  if [[ "$name" != next ]]; then start_database; fi
  wait "$build"

  case "$name" in
    go)
      check go local-go --backup --request GET /api/v1/ping --saturation "Saturation: memory" -- ./serve
      ;;
    rust)
      check rust local-rust --backup --request GET /api/v1/ping --saturation "Saturation: memory" -- ./serve
      ;;
    next)
      check next local-next --probe /api/health --request POST /api/v1/echo --body '{"message":"hello"}' \
        --saturation "Saturation: event loop busy" --saturation "Saturation: event loop delay" -- ./serve
      ;;
  esac
  echo "$STACK: its trace and metrics arrived, and its rules and dashboards are loaded."
done
