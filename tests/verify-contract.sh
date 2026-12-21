#!/usr/bin/env bash
# Runs the same HTTP scenarios against a generated Go API and a generated Rust
# API and fails on any difference a client could see. Then checks the log
# baseline of Go, Rust, and a generated Next.js app from their stdout. Needs
# cargo, go, node, pnpm, psql or PSQL, and DATABASE_SERVER
# (postgres://user:pass@host:port, no database).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
SERVER="${DATABASE_SERVER:?DATABASE_SERVER must be a PostgreSQL URL without a database}"
PSQL="${PSQL:-psql}"
TMP="$(mktemp -d)"
ID="contract_$$"
pids=()

cleanup() {
  status=$?
  if [[ "$status" -ne 0 ]]; then tail -n 8 "$TMP"/*.log >&2 || true; fi
  for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  for stack in go rust; do
    $PSQL "$SERVER/postgres" -qc "DROP DATABASE IF EXISTS ${ID}_$stack WITH (FORCE)" >/dev/null 2>&1 || true
  done
  rm -rf "$TMP"
}
trap cleanup EXIT

generate() {
  "$CLI_BIN" new "$TMP/$1" --registry "$ROOT" --kind backend --stack "$2" --name Contract \
    --preset api --feature sync:library --var "$3" --var http_port=8080 --no-input --no-git >"$TMP/$1.log" 2>&1
  $PSQL "$SERVER/postgres" -qc "CREATE DATABASE ${ID}_$1"
}

generate go go/gin-flat module_path=example.com/verify/contract
generate rust rust/axum crate_name=verify_app
"$CLI_BIN" new "$TMP/next" --registry "$ROOT" --kind frontend --stack next --name Contract \
  --preset frontend --no-input --no-git >"$TMP/next.log" 2>&1

(cd "$TMP/go" && export GOWORK=off && go mod tidy && go build -o api ./cmd/api && go build -o migrate ./cmd/migrate) >"$TMP/go.log" 2>&1 &
go_build=$!
(cd "$TMP/next" && pnpm install && pnpm build) >>"$TMP/next.log" 2>&1 &
next_build=$!
(cd "$TMP/rust" && SQLX_OFFLINE=true cargo build --bins) >"$TMP/rust.log" 2>&1
wait "$go_build"
wait "$next_build"
RUST_BIN="${CARGO_TARGET_DIR:-$TMP/rust/target}/debug"

export APP_ENV=development JSON_UNKNOWN_FIELDS=reject MAX_BODY_BYTES=1024 JWT_SECRET=contract-contract-contract-contract
export REQUEST_TIMEOUT=2s REQUEST_TIMEOUT_SECONDS=2

run() {
  local name="$1" port="$2" migrate="$3" api="$4"
  local url="$SERVER/${ID}_$name?sslmode=disable"
  local -a lock=("$PSQL" "$url" -qc "'BEGIN; LOCK library_items; SELECT pg_sleep(3)'")

  (cd "$TMP/$name" && DATABASE_URL="$url" $migrate) >>"$TMP/$name.log" 2>&1
  (cd "$TMP/$name" && DATABASE_URL="$url" HTTP_PORT="$port" exec "$api") >>"$TMP/$name.log" 2>&1 &
  pids+=("$!")

  for _ in $(seq 50); do
    if curl -fsS "http://127.0.0.1:$port/readyz" >/dev/null 2>&1; then break; fi
    sleep 0.2
  done
  python3 "$ROOT/tests/contract/run.py" "http://127.0.0.1:$port" "${lock[*]}" >"$TMP/$name.json"
}

run go "${GO_PORT:-18081}" "./migrate up" ./api
run rust "${RUST_PORT:-18082}" "$RUST_BIN/migrate" "$RUST_BIN/verify_app"

diff -u "$TMP/go.json" "$TMP/rust.json"
echo "Go and Rust answered every scenario identically."

# The log baseline: each app is started, stopped, and read from stdout.
# A secret-looking variable is planted so a leak into stdout fails the run.
for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
wait "${pids[@]}" 2>/dev/null || true
pids=()
export CONTRACT_PLANTED_SECRET="planted-$ID-secret-value"
logs() {
  local name="$1"
  shift
  python3 "$ROOT/tests/contract/logs.py" "$@" >"$TMP/$name.logs.json" 2>>"$TMP/$name.log" ||
    { cat "$TMP/$name.logs.json" >&2; return 1; }
}
(cd "$TMP/go" && export DATABASE_URL="$SERVER/${ID}_go?sslmode=disable" &&
  logs go "${GO_PORT:-18081}" /api/v1/ping -- ./api)
(cd "$TMP/rust" && export DATABASE_URL="$SERVER/${ID}_rust?sslmode=disable" &&
  logs rust "${RUST_PORT:-18082}" /api/v1/ping -- "$RUST_BIN/verify_app")
(cd "$TMP/next/.next/standalone" && export HOSTNAME=127.0.0.1 &&
  logs next --banner "${NEXT_PORT:-18083}" /api/health -- node server.js)

diff -u "$TMP/go.logs.json" "$TMP/rust.logs.json"
diff -u "$TMP/go.logs.json" "$TMP/next.logs.json"
echo "Go, Rust, and Next.js share the log baseline."
