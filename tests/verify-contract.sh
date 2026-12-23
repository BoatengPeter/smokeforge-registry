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

# Test-only routes for the log baseline, added to the generated copies and never
# to the templates: a route that panics in each stack, and for Next.js the
# Route Handlers the Go and Rust bases already have (a cheap route, a
# parameterised route, and a failing probe).
cat >"$TMP/go/cmd/api/contract_panic.go" <<'GO'
package main

import "github.com/gin-gonic/gin"

type contractPanic struct{}

func (contractPanic) RegisterRoutes(router gin.IRouter) {
	router.GET("/contract/panic", func(*gin.Context) { panic("contract panic") })
}
GO
sed -i 's|// smokeforge:anchor http-options|httpapi.WithRegistrar(contractPanic{}),\n&|' "$TMP/go/cmd/api/main.go"
sed -i 's|// smokeforge:anchor router-media|features.add_routes(axum::Router::new().route("/contract/panic", axum::routing::get(contract_panic)));\n&|' \
  "$TMP/rust/src/main.rs"
printf '\nasync fn contract_panic() -> &'"'"'static str {\n    panic!("contract panic")\n}\n' >>"$TMP/rust/src/main.rs"
contract="$TMP/next/src/app/api/contract"
mkdir -p "$contract/ping" "$contract/items/[id]" "$contract/ready" "$contract/panic"
cat >"$contract/ping/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";
import { jsonOk } from "@/lib/api/response";

export const GET = withApi("/api/contract/ping", () => jsonOk({ message: "pong" }));
TS
cat >"$contract/items/[id]/route.ts" <<'TS'
import { z } from "zod";
import { withApi } from "@/lib/api/handler";
import { jsonOk } from "@/lib/api/response";
import { parseJson } from "@/lib/api/validation";

export const PATCH = withApi("/api/contract/items/[id]", async (request) => {
  await parseJson(request, z.object({ title: z.string() }).strict());
  return jsonOk({});
});
TS
cat >"$contract/ready/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";

export const GET = withApi("/api/contract/ready", () => new Response(null, { status: 503 }), { probe: true });
TS
cat >"$contract/panic/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";

export const GET = withApi("/api/contract/panic", () => {
  throw new Error("contract panic");
});
TS
grep -q 'WithRegistrar(contractPanic' "$TMP/go/cmd/api/main.go"
grep -q 'contract_panic)' "$TMP/rust/src/main.rs"

(cd "$TMP/go" && export GOWORK=off && go mod tidy && go build -o api ./cmd/api && go build -o migrate ./cmd/migrate) >"$TMP/go.log" 2>&1 &
go_build=$!
(cd "$TMP/next" && pnpm install && pnpm build) >>"$TMP/next.log" 2>&1 &
next_build=$!
(cd "$TMP/rust" && SQLX_OFFLINE=true cargo build --bins) >"$TMP/rust.log" 2>&1
wait "$go_build"
wait "$next_build"
RUST_BIN="${CARGO_TARGET_DIR:-$TMP/rust/target}/debug"

export APP_ENV=development JSON_UNKNOWN_FIELDS=reject MAX_BODY_BYTES=1024 JWT_SECRET=contract-contract-contract-contract

# serve NAME PORT API [SETTING...] starts an API and waits until it is ready.
serve() {
  local name="$1" port="$2" api="$3"
  shift 3
  (cd "$TMP/$name" && exec env DATABASE_URL="$SERVER/${ID}_$name?sslmode=disable" HTTP_PORT="$port" "$@" "$api") \
    >>"$TMP/$name.log" 2>&1 &
  pids+=("$!")

  for _ in $(seq 50); do
    if curl -fsS "http://127.0.0.1:$port/readyz" >/dev/null 2>&1; then return; fi
    sleep 0.2
  done
  echo "$name did not become ready" >&2
  return 1
}

run() {
  local name="$1" port="$2" migrate="$3" api="$4"
  local url="$SERVER/${ID}_$name?sslmode=disable"
  local -a lock=("$PSQL" "$url" -qc "'BEGIN; LOCK library_items; SELECT pg_sleep(3)'")

  (cd "$TMP/$name" && DATABASE_URL="$url" $migrate) >>"$TMP/$name.log" 2>&1
  # Hashing a password can take longer than two seconds on a busy machine, so the
  # account is made before the timeout is lowered. The lowered one must stay below
  # the three seconds of the lock.
  serve "$name" "$port" "$api"
  python3 "$ROOT/tests/contract/run.py" sign-up "http://127.0.0.1:$port" "$TMP/$name.account"
  kill "${pids[-1]}"
  wait "${pids[-1]}" || true
  unset 'pids[-1]'

  serve "$name" "$port" "$api" REQUEST_TIMEOUT=2s REQUEST_TIMEOUT_SECONDS=2
  python3 "$ROOT/tests/contract/run.py" scenarios "http://127.0.0.1:$port" "$TMP/$name.account" "${lock[*]}" \
    >"$TMP/$name.json"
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
# Readiness fails while the API's database refuses connections.
database() {
  local db="${ID}_$1" admin="$PSQL $SERVER/postgres -q"
  printf '%s\n' \
    --break-probe "$admin -c \"ALTER DATABASE $db WITH ALLOW_CONNECTIONS false\" -c \"SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '$db'\"" \
    --restore-probe "$admin -c \"ALTER DATABASE $db WITH ALLOW_CONNECTIONS true\""
}
api_options=(--probe /healthz --probe /readyz --failing-probe /readyz --panic /contract/panic --error-contract problem)
mapfile -t go_db < <(database go)
mapfile -t rust_db < <(database rust)
(cd "$TMP/go" && export DATABASE_URL="$SERVER/${ID}_go?sslmode=disable" &&
  logs go "${api_options[@]}" "${go_db[@]}" --route PATCH '/api/v1/library/{id}' '/api/v1/library/{id}' \
    "${GO_PORT:-18081}" /api/v1/ping -- ./api)
(cd "$TMP/rust" && export DATABASE_URL="$SERVER/${ID}_rust?sslmode=disable" &&
  logs rust "${api_options[@]}" "${rust_db[@]}" --route PATCH '/api/v1/library/{id}' '/api/v1/library/{id}' \
    "${RUST_PORT:-18082}" /api/v1/ping -- "$RUST_BIN/verify_app")
(cd "$TMP/next/.next/standalone" && export HOSTNAME=127.0.0.1 &&
  logs next --banner --probe /api/health --failing-probe /api/contract/ready --panic /api/contract/panic \
    --error-contract envelope --route PATCH '/api/contract/items/{id}' '/api/contract/items/{id}' \
    "${NEXT_PORT:-18083}" /api/contract/ping -- node server.js)

diff -u "$TMP/go.logs.json" "$TMP/rust.logs.json"
diff -u "$TMP/go.logs.json" "$TMP/next.logs.json"
echo "Go, Rust, and Next.js share the log baseline."
