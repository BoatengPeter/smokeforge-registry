#!/usr/bin/env bash
# Checks the observability contract of generated Go, Rust, and Next.js apps with
# a fake OTLP/HTTP receiver (contract/otlp.py). Each stack gets one app with the
# observability feature and one without it; Go and Rust get a third, with the
# feature, whose rate-limit store (Redis) is unreachable. The summaries of the
# stacks that run must be identical except for the runtime-metric list and the
# Next.js exceptions listed in comparable below. Hermetic at run time: no
# database, no Redis, no collector, no network beyond 127.0.0.1. Needs python3,
# SMOKEFORGE_BIN, and go, cargo, or node with pnpm for the stacks that run.
#
# The other scenarios (Go and Rust) also need docker and curl. Each one
# starts only the throwaway containers it uses, on random ports of 127.0.0.1, and
# removes them when it ends:
#   recovery  Redis, started after the API: its rate limits become shared
#   data      PostgreSQL and MinIO: SQL, outgoing HTTP, and object storage spans
#   jobs      RabbitMQ and Redis: Redis, publish, worker, and scheduler spans
#   search    Meilisearch: search spans
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
# TELEMETRY_STACK picks the stacks, separated by spaces.
read -ra STACKS <<<"${TELEMETRY_STACK:-go/gin-flat rust/axum next}"
PORT="${TELEMETRY_PORT:-18091}"
# TELEMETRY_SCENARIOS picks the scenarios; "contract" is everything that needs
# no container, so TELEMETRY_SCENARIOS=contract runs without docker.
read -ra SCENARIOS <<<"${TELEMETRY_SCENARIOS:-contract recovery data jobs search}"
# TELEMETRY_WORKDIR keeps the generated projects and summaries for a rerun.
TMP="${TELEMETRY_WORKDIR:-$(mktemp -d)}"
mkdir -p "$TMP"
containers=()
remove_containers() {
  if [[ ${#containers[@]} -gt 0 ]]; then docker rm -fv "${containers[@]}" >/dev/null 2>&1 || true; fi
  containers=()
}
trap 'status=$?; remove_containers; if [[ $status -ne 0 ]]; then tail -n 20 "$TMP"/*.log >&2 || true; fi; [[ -n "${TELEMETRY_WORKDIR:-}" ]] || rm -rf "$TMP"' EXIT
export SERVICE_NAME=telemetry-contract
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$TMP/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}" CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"

generate() {
  local name="$1" stack="$2"
  shift 2
  "$CLI_BIN" new "$TMP/$name" --registry "$ROOT" --kind backend --stack "$stack" --name Telemetry \
    --preset api-custom "$@" --var http_port=8080 --no-input --no-git >"$TMP/$name.log" 2>&1
}

# The routes below are test-only: they are added to the generated copies and
# never to the templates. Each stack gets a parameterised route, a route that
# binds a JSON body, and a route that answers 500.
build_go() {
  local name="$1"
  shift
  generate "$name" "$STACK" --var module_path=example.com/verify/telemetry "$@"
  cat >"$TMP/$name/cmd/api/contract_routes.go" <<'GO'
package main

import (
	"net/http"

	"github.com/gin-gonic/gin"
)

type contractRoutes struct{}

func (contractRoutes) RegisterRoutes(router gin.IRouter) {
	router.GET("/contract/items/:id", func(c *gin.Context) { c.Status(http.StatusNoContent) })
	router.GET("/contract/failing", func(c *gin.Context) { c.Status(http.StatusInternalServerError) })
	router.POST("/contract/echo", func(c *gin.Context) {
		var body struct {
			Name string `json:"name" binding:"required"`
		}
		if err := c.ShouldBindJSON(&body); err != nil {
			c.Status(http.StatusBadRequest)

			return
		}
		c.JSON(http.StatusOK, body)
	})
}
GO
  sed -i 's|// smokeforge:anchor http-options|httpapi.WithRegistrar(contractRoutes{}),\n&|' "$TMP/$name/cmd/api/main.go"
  grep -q 'WithRegistrar(contractRoutes' "$TMP/$name/cmd/api/main.go"
  (cd "$TMP/$name" && export GOWORK=off && go mod tidy && go build -o api ./cmd/api) >>"$TMP/$name.log" 2>&1
}

build_rust() {
  local name="$1"
  shift
  generate "$name" "$STACK" --var crate_name=telemetry_app "$@"
  sed -i 's|// smokeforge:anchor router-media|features.add_routes(contract_routes());\n&|' "$TMP/$name/src/main.rs"
  grep -q 'contract_routes())' "$TMP/$name/src/main.rs"
  cat >>"$TMP/$name/src/main.rs" <<'RUST'

#[derive(serde::Deserialize, serde::Serialize)]
struct ContractBody {
    name: String,
}

fn contract_routes() -> axum::Router {
    use axum::{Json, Router, http::StatusCode, routing};
    use telemetry_app::json::ValidJson;

    Router::new()
        .route("/contract/items/{id}", routing::get(|| async { StatusCode::NO_CONTENT }))
        .route("/contract/failing", routing::get(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
        .route(
            "/contract/echo",
            routing::post(|ValidJson(body): ValidJson<ContractBody>| async { Json(body) }),
        )
}
RUST
  # The projects share a target directory, so each keeps its own binary.
  (cd "$TMP/$name" && cargo build --bin telemetry_app && cp "$CARGO_TARGET_DIR/debug/telemetry_app" api) \
    >>"$TMP/$name.log" 2>&1
}

# Next.js has no ping route, so its copy also gets one, written as
# docs/OBSERVABILITY.md describes a custom span and a business metric.
build_next() {
  local name="$1"
  shift
  "$CLI_BIN" new "$TMP/$name" --registry "$ROOT" --kind frontend --stack next --name Telemetry \
    --preset frontend "$@" --var package_manager=pnpm --no-input --no-git >"$TMP/$name.log" 2>&1
  local api="$TMP/$name/src/app/api"
  mkdir -p "$api/v1/ping" "$api/contract/items/[id]" "$api/contract/failing"
  cat >"$api/v1/ping/route.ts" <<'TS'
import { metrics, trace } from "@opentelemetry/api";
import { withApi } from "@/lib/api/handler";
import { jsonOk } from "@/lib/api/response";

const tracer = trace.getTracer("contract");
const calls = metrics.getMeter("contract").createCounter("app.ping.calls", { unit: "{call}" });

export const GET = withApi("/api/v1/ping", () =>
  tracer.startActiveSpan("ping", (span) => {
    calls.add(1, { outcome: "success" });
    span.end();

    return jsonOk({ message: "pong" });
  }),
);
TS
  cat >"$api/contract/items/[id]/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";

export const GET = withApi("/api/contract/items/[id]", () => new Response(null, { status: 204 }));
TS
  cat >"$api/contract/failing/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";

export const GET = withApi("/api/contract/failing", () => new Response(null, { status: 500 }));
TS
  # Same start command as the other stacks: ./api in the project directory.
  printf '#!/bin/sh\nexec node .next/standalone/server.js\n' >"$TMP/$name/api"
  # Both copies declare the same packages, so the second reuses the first's lockfile.
  cp "$TMP/next-exporting/pnpm-lock.yaml" "$TMP/$name/" 2>/dev/null || true
  (cd "$TMP/$name" && pnpm install --prefer-offline --no-frozen-lockfile && pnpm build) >>"$TMP/$name.log" 2>&1
  chmod +x "$TMP/$name/api"
}

build() {
  if [[ -x "$TMP/$1/api" && -n "${TELEMETRY_WORKDIR:-}" ]]; then return; fi
  rm -rf "${TMP:?}/$1"
  "build_$LANGUAGE" "$@"
}

telemetry() {
  local name="$1" mode="$2"
  shift 2
  (cd "$TMP/$name" && python3 "$ROOT/tests/contract/telemetry.py" --service "$SERVICE_NAME" \
    --route "$prefix/contract/items/{id}" "$prefix/contract/items/{id}" --echo "$prefix/contract/echo" \
    --failing "$prefix/contract/failing" \
    "$@" "$mode" "$PORT" -- ./api) \
    >"$TMP/$name.json" 2>>"$TMP/$name.log" || { cat "$TMP/$name.json" >&2; return 1; }
  cat "$TMP/$name.json"
}

selected() { [[ " ${SCENARIOS[*]} " == *" $1 "* ]]; }

# container NAME PORT IMAGE [DOCKER OPTION...] [-- COMMAND...] starts a
# throwaway container and sets ADDRESS to where PORT is published.
container() {
  local name="telemetry-$1-$$" port="$2" image="$3"
  local -a run=()
  shift 3
  while [[ $# -gt 0 && "$1" != -- ]]; do run+=("$1"); shift; done
  if [[ $# -gt 0 ]]; then shift; fi
  containers+=("$name")
  docker run -d --name "$name" -p "127.0.0.1::$port" "${run[@]}" "$image" "$@" >/dev/null
  ADDRESS="$(docker port "$name" "$port/tcp" | head -n 1)"
}

# eventually COMMAND... retries until the command succeeds, for up to a minute.
eventually() {
  local deadline=$((SECONDS + 60))
  until "$@" >/dev/null 2>&1; do
    if ((SECONDS > deadline)); then
      echo "gave up waiting for: $*" >&2
      return 1
    fi
    sleep 0.5
  done
}

# build_command NAME COMMAND... builds further commands of a generated project.
build_command() {
  local name="$1" command
  shift
  for command in "$@"; do
    if [[ -x "$TMP/$name/$command" && -n "${TELEMETRY_WORKDIR:-}" ]]; then continue; fi
    case "$LANGUAGE" in
      go) (cd "$TMP/$name" && GOWORK=off go build -o "$command" "./cmd/$command") >>"$TMP/$name.log" 2>&1 ;;
      rust)
        (cd "$TMP/$name" && cargo build --bin "$command" && cp "$CARGO_TARGET_DIR/debug/$command" "$command") \
          >>"$TMP/$name.log" 2>&1
        ;;
    esac
  done
}

# The API starts while nothing listens on the port that Redis gets later.
recovery_scenario() (
  trap remove_containers EXIT
  local port name="telemetry-recovery-$$"
  port="$(python3 -c 'import socket; s = socket.create_server(("127.0.0.1", 0)); print(s.getsockname()[1])')"
  export REDIS_URL="redis://127.0.0.1:$port/0"
  build "$LANGUAGE-store" --feature observability --feature cache:redis
  # The same project under a second name, so each mode keeps its own summary.
  ln -sfn "$LANGUAGE-store" "$TMP/$LANGUAGE-recovery"
  containers+=("$name")
  telemetry "$LANGUAGE-recovery" store-recovery \
    --start-store "docker run -d --name $name -p 127.0.0.1:$port:6379 redis:7-alpine"
)

data_scenario() (
  trap remove_containers EXIT
  local postgres
  # Set here because the generated .env holds a random secret.
  export MEDIA_S3_ACCESS_KEY=telemetry MEDIA_S3_SECRET_KEY=telemetry-storage-key
  container postgres 5432 postgres:17-alpine --tmpfs /var/lib/postgresql/data \
    -e POSTGRES_USER=app -e POSTGRES_PASSWORD=app -e POSTGRES_DB=app
  postgres="$ADDRESS"
  # The image compose.media.yaml pins.
  container minio 9000 "$(sed -n 's/^ *image: \(.*\/minio:.*\)$/\1/p' "$ROOT/overlays/backend/go/media/minio/files/compose.media.yaml")" \
    --tmpfs /data -u 0:0 -e MINIO_ROOT_USER="$MEDIA_S3_ACCESS_KEY" -e MINIO_ROOT_PASSWORD="$MEDIA_S3_SECRET_KEY" -- server /data
  export MEDIA_S3_ENDPOINT="http://$ADDRESS" MEDIA_S3_PUBLIC_ENDPOINT="http://$ADDRESS"
  export DATABASE_URL="postgres://app:app@$postgres/app?sslmode=disable"
  export JWT_SECRET=telemetry-telemetry-telemetry-telemetry
  build "$LANGUAGE-data" --feature database:postgres --feature auth:jwt --feature media \
    --feature media-provider:minio --feature observability
  build_command "$LANGUAGE-data" migrate
  eventually docker exec "${containers[0]}" pg_isready -h 127.0.0.1 -U app
  eventually curl -fsS --aws-sigv4 aws:amz:us-east-1:s3 --user "$MEDIA_S3_ACCESS_KEY:$MEDIA_S3_SECRET_KEY" \
    -X PUT "$MEDIA_S3_ENDPOINT/media"
  (cd "$TMP/$LANGUAGE-data" && ./migrate up) >>"$TMP/$LANGUAGE-data.log" 2>&1
  telemetry "$LANGUAGE-data" dependencies --dependency postgres --dependency http --dependency storage
)

jobs_scenario() (
  trap remove_containers EXIT
  container redis 6379 redis:7-alpine
  export REDIS_URL="redis://$ADDRESS/0" REDIS_DIAL_TIMEOUT=5s
  container rabbitmq 5672 rabbitmq:4-alpine -e RABBITMQ_DEFAULT_USER=app -e RABBITMQ_DEFAULT_PASS=app
  export RABBITMQ_URL="amqp://app:app@$ADDRESS/"
  build "$LANGUAGE-jobs" --feature queue:rabbitmq --feature cache:redis --feature scheduler:leader \
    --feature observability
  build_command "$LANGUAGE-jobs" worker scheduler
  # As the server's user: a check by root that comes first creates the Erlang
  # cookie, and the server cannot read it.
  eventually docker exec -u rabbitmq "${containers[1]}" rabbitmq-diagnostics -q check_port_connectivity
  telemetry "$LANGUAGE-jobs" dependencies --dependency redis --dependency jobs \
    --worker ./worker --scheduler ./scheduler "${destination[@]}"
)

search_scenario() (
  trap remove_containers EXIT
  container meilisearch 7700 getmeili/meilisearch:v1.6 -e MEILI_NO_ANALYTICS=true \
    -e MEILI_MASTER_KEY=telemetry-search-key
  export SEARCH_URL="http://$ADDRESS" SEARCH_API_KEY=telemetry-search-key
  local -a authorized=(curl -fsS -H "Authorization: Bearer $SEARCH_API_KEY")
  build "$LANGUAGE-search" --feature search:meilisearch --feature observability
  eventually "${authorized[@]}" -H 'Content-Type: application/json' -d '{"uid":"documents"}' "$SEARCH_URL/indexes"
  eventually "${authorized[@]}" "$SEARCH_URL/indexes/documents"
  telemetry "$LANGUAGE-search" dependencies --dependency search
)

# Nothing listens on port 1, so every rate-limit decision hits a store error. Go and
# Rust name the time they wait for Redis at startup differently.
export REDIS_URL=redis://127.0.0.1:1/0 REDIS_DIAL_TIMEOUT=200ms REDIS_TIMEOUT_SECONDS=1

for STACK in "${STACKS[@]}"; do
  LANGUAGE="${STACK%%/*}"
  prefix=""
  options=()
  destination=()
  case "$LANGUAGE" in
    go)
      runtime=(--runtime-metric go.goroutine.count --runtime-metric go.memory.used)
      ;;
    rust)
      # The scenarios' databases are empty when the queries are compiled.
      export SQLX_OFFLINE=true
      runtime=(--runtime-metric process.cpu.time --runtime-metric process.memory.usage
        --runtime-metric process.unix.file_descriptor.count)
      # Rust publishes to the queue through the default exchange.
      destination=(--job-destination smokeforge.jobs)
      ;;
    next)
      prefix=/api
      runtime=(--runtime-metric nodejs.eventloop.delay.p50 --runtime-metric nodejs.eventloop.delay.p99
        --runtime-metric nodejs.eventloop.delay.max --runtime-metric nodejs.eventloop.utilization)
      options=(--probe /api/health --framework --no-hardening)
      export HOSTNAME=127.0.0.1
      ;;
    *)
      echo "TELEMETRY_STACK: unsupported stack $STACK" >&2
      exit 1
      ;;
  esac

  if selected contract; then
    build "$LANGUAGE-exporting" --feature observability
    build "$LANGUAGE-absent"
    telemetry "$LANGUAGE-exporting" exporting "${options[@]}" "${runtime[@]}"
    telemetry "$LANGUAGE-absent" absent "${options[@]}"
    # Next.js has no rate limiter, so no store to fail open from.
    if [[ "$LANGUAGE" != next ]]; then
      build "$LANGUAGE-store" --feature observability --feature cache:redis
      telemetry "$LANGUAGE-store" store-errors
    fi
    echo "$STACK meets the observability contract."
  fi

  # Next.js calls no dependency of its own.
  if [[ "$LANGUAGE" == next ]]; then continue; fi
  for scenario in recovery data jobs search; do
    if ! selected "$scenario"; then continue; fi
    if ! docker info >/dev/null 2>&1; then
      echo "The $scenario scenario needs docker; TELEMETRY_SCENARIOS=contract runs without it." >&2
      exit 1
    fi
    "${scenario}_scenario"
    echo "$STACK passes the $scenario scenario."
  done
done

# Only the runtime metrics may differ between stacks. Next.js has no rate
# limiter and no JSON_UNKNOWN_FIELDS, answers unknown methods itself, and is
# also checked for query strings on the spans Next.js emits, so comparisons
# with it leave those entries out on both sides.
comparable() {
  python3 -c 'import json, sys
summary = json.load(open(sys.argv[1]))
summary.get("request metrics", {}).pop("runtime metrics", None)
if sys.argv[2] == "next":
    for entry in ("rate limits", "unknown JSON fields", "unknown method", "query strings"):
        summary.pop(entry, None)
    for metric in ("http.server.rate_limit.decisions", "http.server.unknown_json_fields"):
        summary.get("app metrics", {}).pop(metric, None)
print(json.dumps(summary, indent=2, sort_keys=True))' "$1" "$2"
}
# Every stack is compared with the first one.
first="${STACKS[0]%%/*}"
for STACK in "${STACKS[@]:1}"; do
  other="${STACK%%/*}"
  exceptions=none
  modes=()
  if selected contract; then modes+=(exporting absent); fi
  if [[ "$first" == next || "$other" == next ]]; then
    exceptions=next
  else
    if selected contract; then modes+=(store); fi
    for scenario in recovery data jobs search; do
      if selected "$scenario"; then modes+=("$scenario"); fi
    done
  fi
  for mode in "${modes[@]}"; do
    diff -u --label "$first $mode" --label "$other $mode" \
      <(comparable "$TMP/$first-$mode.json" "$exceptions") <(comparable "$TMP/$other-$mode.json" "$exceptions")
  done
  echo "$first and $other emit identical telemetry: ${modes[*]}."
done
