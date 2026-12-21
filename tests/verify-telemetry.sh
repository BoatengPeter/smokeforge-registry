#!/usr/bin/env bash
# Checks the observability contract of generated Go and Rust APIs with a fake
# OTLP/HTTP receiver inside contract/telemetry.py. Each stack gets one API with
# the observability feature, one without it, and one with the feature whose
# rate-limit store (Redis) is unreachable. When both stacks run, their
# summaries must be identical except for the runtime-metric list. Hermetic: no
# database, no Redis, no collector, no network beyond 127.0.0.1. Needs python3,
# SMOKEFORGE_BIN, and go or cargo for the stacks that run.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
# TELEMETRY_STACK picks the stacks, separated by spaces.
read -ra STACKS <<<"${TELEMETRY_STACK:-go/gin-flat rust/axum}"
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

build() {
  if [[ -x "$TMP/$1/api" && -n "${TELEMETRY_WORKDIR:-}" ]]; then return; fi
  rm -rf "${TMP:?}/$1"
  "build_$LANGUAGE" "$@"
}

telemetry() {
  local name="$1" mode="$2"
  shift 2
  (cd "$TMP/$name" && python3 "$ROOT/tests/contract/telemetry.py" --service "$SERVICE_NAME" \
    --route '/contract/items/{id}' '/contract/items/{id}' --echo /contract/echo --failing /contract/failing \
    "$@" "$mode" "$PORT" -- ./api) \
    >"$TMP/$name.json" 2>>"$TMP/$name.log" || { cat "$TMP/$name.json" >&2; return 1; }
  cat "$TMP/$name.json"
}

for STACK in "${STACKS[@]}"; do
  LANGUAGE="${STACK%%/*}"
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
    *)
      echo "TELEMETRY_STACK: unsupported stack $STACK" >&2
      exit 1
      ;;
  esac

  build "$LANGUAGE-exporting" --feature observability
  build "$LANGUAGE-absent"
  build "$LANGUAGE-store" --feature observability --feature cache:redis
  telemetry "$LANGUAGE-exporting" exporting "${runtime[@]}"
  telemetry "$LANGUAGE-absent" absent
  telemetry "$LANGUAGE-store" store-errors "${outage[@]}"
  echo "$STACK meets the observability contract."
done

# Only the runtime metrics may differ between stacks.
comparable() {
  python3 -c 'import json, sys
summary = json.load(open(sys.argv[1]))
summary.get("request metrics", {}).pop("runtime metrics", None)
print(json.dumps(summary, indent=2, sort_keys=True))' "$1"
}
if [[ " ${STACKS[*]} " == *" go/"* && " ${STACKS[*]} " == *" rust/"* ]]; then
  for mode in exporting absent store; do
    diff -u --label "go $mode" --label "rust $mode" \
      <(comparable "$TMP/go-$mode.json") <(comparable "$TMP/rust-$mode.json")
  done
  echo "Go and Rust emit identical telemetry."
fi
