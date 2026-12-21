#!/usr/bin/env bash
# Checks the observability contract of generated Go APIs with a fake OTLP/HTTP
# receiver inside contract/telemetry.py: one API with the observability
# feature, one without it, and one with the feature whose rate-limit store
# (Redis) is unreachable. Hermetic: no database, no collector, no network
# beyond 127.0.0.1. Needs go, python3, and SMOKEFORGE_BIN.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
STACK="${TELEMETRY_STACK:-go/gin-flat}"
# TELEMETRY_WORKDIR keeps the generated projects for a rerun.
TMP="${TELEMETRY_WORKDIR:-$(mktemp -d)}"
mkdir -p "$TMP"
trap 'status=$?; if [[ $status -ne 0 ]]; then tail -n 20 "$TMP"/*.log >&2 || true; fi; [[ -n "${TELEMETRY_WORKDIR:-}" ]] || rm -rf "$TMP"' EXIT

generate() {
  local name="$1"
  shift
  if [[ -x "$TMP/$name/api" && -n "${TELEMETRY_WORKDIR:-}" ]]; then return; fi
  rm -rf "${TMP:?}/$name"
  "$CLI_BIN" new "$TMP/$name" --registry "$ROOT" --kind backend --stack "$STACK" --name Telemetry \
    --preset api-custom "$@" --var module_path=example.com/verify/telemetry --var http_port=8080 \
    --no-input --no-git >"$TMP/$name.log" 2>&1

  # Test-only routes, added to the generated copy and never to the template:
  # a parameterised route and a route that binds a JSON body.
  cat >"$TMP/$name/cmd/api/contract_routes.go" <<'GO'
package main

import (
	"net/http"

	"github.com/gin-gonic/gin"
)

type contractRoutes struct{}

func (contractRoutes) RegisterRoutes(router gin.IRouter) {
	router.GET("/contract/items/:id", func(c *gin.Context) { c.Status(http.StatusNoContent) })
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

generate exporting --feature observability
generate absent
generate store --feature observability --feature cache:redis

export SERVICE_NAME=telemetry-contract
telemetry() {
  local name="$1" mode="$2" port="$3"
  shift 3
  (cd "$TMP/$name" && env "$@" python3 "$ROOT/tests/contract/telemetry.py" --service "$SERVICE_NAME" \
    --route '/contract/items/{id}' '/contract/items/{id}' --echo /contract/echo "$mode" "$port" -- ./api) \
    >"$TMP/$name.json" 2>>"$TMP/$name.log" || { cat "$TMP/$name.json" >&2; return 1; }
  cat "$TMP/$name.json"
}

telemetry exporting exporting "${TELEMETRY_PORT:-18091}"
telemetry absent absent "${TELEMETRY_PORT:-18091}"
# Nothing listens on port 1, so every rate-limit decision hits a store error.
telemetry store store-errors "${TELEMETRY_PORT:-18091}" REDIS_URL=redis://127.0.0.1:1/0 REDIS_DIAL_TIMEOUT=200ms
echo "Go meets the observability contract."
