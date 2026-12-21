#!/usr/bin/env bash
# Checks the observability contract of generated Go, Rust, and Next.js apps with
# a fake OTLP/HTTP receiver (contract/otlp.py). Each stack gets one app with the
# observability feature and one without it; Go and Rust get a third, with the
# feature, whose rate-limit store (Redis) is unreachable. The summaries of the
# stacks that run must be identical except for the runtime-metric list and the
# Next.js exceptions listed in comparable below. Hermetic at run time: no
# database, no Redis, no collector, no network beyond 127.0.0.1. Needs python3,
# SMOKEFORGE_BIN, and go, cargo, or node with pnpm for the stacks that run.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
# TELEMETRY_STACK picks the stacks, separated by spaces.
read -ra STACKS <<<"${TELEMETRY_STACK:-go/gin-flat rust/axum next}"
PORT="${TELEMETRY_PORT:-18091}"
# TELEMETRY_WORKDIR keeps the generated projects and summaries for a rerun.
TMP="${TELEMETRY_WORKDIR:-$(mktemp -d)}"
mkdir -p "$TMP"
trap 'status=$?; if [[ $status -ne 0 ]]; then tail -n 20 "$TMP"/*.log >&2 || true; fi; [[ -n "${TELEMETRY_WORKDIR:-}" ]] || rm -rf "$TMP"' EXIT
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

for STACK in "${STACKS[@]}"; do
  LANGUAGE="${STACK%%/*}"
  prefix=""
  options=()
  case "$LANGUAGE" in
    go)
      runtime=(--runtime-metric go.goroutine.count --runtime-metric go.memory.used)
      outage=()
      # Nothing listens on port 1, so every rate-limit decision hits a store error.
      export REDIS_URL=redis://127.0.0.1:1/0 REDIS_DIAL_TIMEOUT=200ms
      ;;
    rust)
      runtime=(--runtime-metric process.cpu.time --runtime-metric process.memory.usage
        --runtime-metric process.unix.file_descriptor.count)
      # The Rust API falls back to in-process limits when Redis is down at
      # startup, so its store goes away once the API is ready.
      outage=(--redis-outage)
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

  build "$LANGUAGE-exporting" --feature observability
  build "$LANGUAGE-absent"
  telemetry "$LANGUAGE-exporting" exporting "${options[@]}" "${runtime[@]}"
  telemetry "$LANGUAGE-absent" absent "${options[@]}"
  # Next.js has no rate limiter, so no store to fail open from.
  if [[ "$LANGUAGE" != next ]]; then
    build "$LANGUAGE-store" --feature observability --feature cache:redis
    telemetry "$LANGUAGE-store" store-errors "${outage[@]}"
  fi
  echo "$STACK meets the observability contract."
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
  modes=(exporting absent store)
  if [[ "$first" == next || "$other" == next ]]; then
    exceptions=next
    modes=(exporting absent)
  fi
  for mode in "${modes[@]}"; do
    diff -u --label "$first $mode" --label "$other $mode" \
      <(comparable "$TMP/$first-$mode.json" "$exceptions") <(comparable "$TMP/$other-$mode.json" "$exceptions")
  done
  echo "$first and $other emit identical telemetry."
done
