#!/usr/bin/env bash
# Checks error-tracking:sentry in generated Go, Rust, and Next.js apps against a
# fake Sentry ingest endpoint (contract/ingest.py). For each stack it:
#   1. adds the feature to a generated project, removes it again, and requires
#      the project to be exactly what it was;
#   2. runs contract/error_tracking.py against an app with the feature alone;
#   3. runs it against an app that also has observability, whose events must
#      carry the request's trace ID;
#   4. for Go and Rust, runs it against a worker whose jobs fail and a scheduler
#      whose queue goes away. This step (jobs) needs docker, for a throwaway
#      RabbitMQ on a random port of 127.0.0.1.
# The summaries of the stacks that run must be identical. Hermetic at run time:
# no Sentry account, no database, no network beyond 127.0.0.1. Needs python3,
# SMOKEFORGE_BIN, and go, cargo, or node with pnpm for the stacks that run.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
# ERROR_TRACKING_STACK picks the stacks, separated by spaces.
read -ra STACKS <<<"${ERROR_TRACKING_STACK:-go/gin-flat rust/axum next}"
# ERROR_TRACKING_STEPS picks the steps: remove, alone, traces, jobs.
read -ra STEPS <<<"${ERROR_TRACKING_STEPS:-remove alone traces jobs}"
PORT="${ERROR_TRACKING_PORT:-18093}"
# ERROR_TRACKING_WORKDIR keeps the generated projects and summaries for a rerun.
TMP="${ERROR_TRACKING_WORKDIR:-$(mktemp -d)}"
mkdir -p "$TMP"
rabbitmq=""
remove_rabbitmq() {
  if [[ -n "$rabbitmq" ]]; then docker rm -fv "$rabbitmq" >/dev/null 2>&1 || true; fi
  rabbitmq=""
}
trap 'status=$?; remove_rabbitmq; if [[ $status -ne 0 ]]; then tail -n 20 "$TMP"/*.log >&2 || true; fi; [[ -n "${ERROR_TRACKING_WORKDIR:-}" ]] || rm -rf "$TMP"' EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$TMP/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}" CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
export PYTHONDONTWRITEBYTECODE=1
SENTRY=error-tracking:sentry

generate() {
  local name="$1"
  shift
  local -a target=(--kind backend --stack "$STACK" --preset api-custom --var http_port=8080)
  case "$LANGUAGE" in
    go) target+=(--var module_path=example.com/verify/errors) ;;
    rust) target+=(--var crate_name=errors_app) ;;
    next) target=(--kind frontend --stack next --preset frontend --var package_manager=pnpm) ;;
  esac
  rm -rf "${TMP:?}/$name"
  "$CLI_BIN" new "$TMP/$name" --registry "$ROOT" --name Errors "${target[@]}" "$@" --no-input --no-git \
    >"$TMP/$name.log" 2>&1
}

# The routes below are test-only: they are added to the generated copies and
# never to the templates. One puts its body into the event's context and panics,
# one fails unexpectedly, and one answers 500 on purpose.
routes_go() {
  cat >"$TMP/$1/cmd/api/contract_routes.go" <<'GO'
package main

import (
	"errors"
	"fmt"
	"net/http"

	"example.com/verify/errors/internal/response"
	"github.com/getsentry/sentry-go"
	"github.com/gin-gonic/gin"
	"go.uber.org/zap"
)

type contractRoutes struct{ logger *zap.Logger }

func (r contractRoutes) RegisterRoutes(router gin.IRouter) {
	router.POST("/contract/panic", func(c *gin.Context) {
		var body map[string]any
		if err := c.ShouldBindJSON(&body); err != nil {
			c.Status(http.StatusBadRequest)

			return
		}
		hub := sentry.CurrentHub().Clone()
		hub.Scope().SetContext("contract", body)
		c.Request = c.Request.WithContext(sentry.SetHubOnContext(c.Request.Context(), hub))
		panic("contract panic")
	})
	router.GET("/contract/error", func(c *gin.Context) {
		response.WriteInternalError(c, r.logger, fmt.Errorf("load order: %w", errors.New("connection refused")))
	})
	router.GET("/contract/deliberate", func(c *gin.Context) { c.Status(http.StatusInternalServerError) })
}
GO
  sed -i 's|// smokeforge:anchor http-options|httpapi.WithRegistrar(contractRoutes{logger: logger}),\n&|' "$TMP/$1/cmd/api/main.go"
  grep -q 'WithRegistrar(contractRoutes' "$TMP/$1/cmd/api/main.go"
}

routes_rust() {
  sed -i 's|// smokeforge:anchor router-media|features.add_routes(contract_routes());\n&|' "$TMP/$1/src/main.rs"
  grep -q 'contract_routes())' "$TMP/$1/src/main.rs"
  cat >>"$TMP/$1/src/main.rs" <<'RUST'

type ContractBody = std::collections::BTreeMap<String, serde_json::Value>;

async fn contract_panic(axum::Json(body): axum::Json<ContractBody>) {
    sentry::configure_scope(|scope| {
        scope.set_context("contract", sentry::protocol::Context::Other(body));
    });
    panic!("contract panic");
}

async fn contract_error() -> errors_app::error::AppError {
    errors_app::error::AppError::internal("could not load the order")
}

fn contract_routes() -> axum::Router {
    use axum::routing::{get, post};

    axum::Router::new()
        .route("/contract/panic", post(contract_panic))
        .route("/contract/error", get(contract_error))
        .route(
            "/contract/deliberate",
            get(|| async { axum::http::StatusCode::INTERNAL_SERVER_ERROR }),
        )
}
RUST
}

compile_go() { (cd "$TMP/$1" && export GOWORK=off && go mod tidy && go build -o api ./cmd/api); }

compile_rust() {
  (cd "$TMP/$1" && cargo build)
  cp "$CARGO_TARGET_DIR/debug/errors_app" "$TMP/$1/api"
}

routes_next() {
  local api="$TMP/$1/src/app/api/contract"
  mkdir -p "$api/panic" "$api/error" "$api/deliberate"
  cat >"$api/panic/route.ts" <<'TS'
import * as Sentry from "@sentry/node";
import { withApi } from "@/lib/api/handler";

export const POST = withApi("/api/contract/panic", async (request) => {
  Sentry.setContext("contract", (await request.json()) as Record<string, unknown>);
  throw new Error("contract panic");
});
TS
  cat >"$api/error/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";

export const GET = withApi("/api/contract/error", () => {
  throw new Error("load order", { cause: new Error("connection refused") });
});
TS
  cat >"$api/deliberate/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";

export const GET = withApi("/api/contract/deliberate", () => new Response(null, { status: 500 }));
TS
  # Same start command as the other stacks: ./api in the project directory.
  printf '#!/bin/sh\nexec node .next/standalone/server.js\n' >"$TMP/$1/api"
}

compile_next() {
  # Both copies declare the same packages, so the second reuses the first's lockfile.
  cp "$TMP/next-alone/pnpm-lock.yaml" "$TMP/$1/" 2>/dev/null || true
  (cd "$TMP/$1" && pnpm install --prefer-offline --no-frozen-lockfile && pnpm build) || return 1
  # Static files are public, so a normal build must not leave source maps there.
  if ! grep -rq "debugId=" "$TMP/$1/.next/static" || [[ -n "$(find "$TMP/$1/.next/static" -name '*.map')" ]]; then
    echo "want debug IDs and no source maps in .next/static"
    return 1
  fi
  chmod +x "$TMP/$1/api"
}

build() {
  local name="$1"
  shift
  if [[ -x "$TMP/$name/api" && -n "${ERROR_TRACKING_WORKDIR:-}" ]]; then return; fi
  generate "$name" "$@"
  "routes_$LANGUAGE" "$name"
  "compile_$LANGUAGE" "$name" >>"$TMP/$name.log" 2>&1
}

track() {
  local name="$1"
  shift
  (cd "$TMP/$name" && python3 "$ROOT/tests/contract/error_tracking.py" --panic "$prefix/contract/panic" \
    --error "$prefix/contract/error" --deliberate "$prefix/contract/deliberate" --probe "$probe" "$@" "$PORT" -- ./api) \
    >"$TMP/$name.json" 2>>"$TMP/$name.log" || { cat "$TMP/$name.json" >&2; return 1; }
  cat "$TMP/$name.json"
}

# The generated copy's heartbeat job fails with an error, and with a panic when it is
# retried. Its payload is marked, because no event may hold one.
break_jobs_go() {
  local job="$TMP/$1/internal/jobs/heartbeat/heartbeat.go"
  sed -i -e '/^func (h \*Handler) Handle/,/^}/s|^\treturn nil$|\tif job.Attempt > 0 {\n\t\tpanic("no order")\n\t}\n\n\treturn fmt.Errorf("no order")|' \
    -e 's|^\t}{ScheduledAt: now.UTC()})|\t\tNote string\n\t}{ScheduledAt: now.UTC(), Note: "planted-job-payload"})|' "$job"
  grep -q 'panic("no order")' "$job" && grep -q planted-job-payload "$job"
}

break_jobs_rust() {
  local handler="$TMP/$1/src/queue/rabbitmq.rs" scheduler="$TMP/$1/src/bin/scheduler.rs"
  sed -i '/^impl Handler for HeartbeatHandler/,/^}/s|^        Ok(())$|        assert!(job.attempt == 0, "no order");\n\n        Err(QueueError::Message("no order".to_owned()))|' "$handler"
  sed -i 's|serde_json::json!({})|serde_json::json!({"note": "planted-job-payload"})|' "$scheduler"
  grep -q '"no order".to_owned' "$handler" && grep -q planted-job-payload "$scheduler"
}

compile_jobs_go() {
  (cd "$TMP/$1" && export GOWORK=off && go mod tidy && go build -o worker ./cmd/worker && go build -o scheduler ./cmd/scheduler)
}

compile_jobs_rust() {
  (cd "$TMP/$1" && cargo build --bin worker --bin scheduler)
  cp "$CARGO_TARGET_DIR/debug/worker" "$CARGO_TARGET_DIR/debug/scheduler" "$TMP/$1/"
}

check_jobs() {
  local name="$LANGUAGE-jobs" address deadline
  if [[ ! -x "$TMP/$name/scheduler" || -z "${ERROR_TRACKING_WORKDIR:-}" ]]; then
    generate "$name" --feature "$SENTRY" --feature observability --feature queue:rabbitmq
    "break_jobs_$LANGUAGE" "$name"
    "compile_jobs_$LANGUAGE" "$name" >>"$TMP/$name.log" 2>&1
  fi
  rabbitmq="errors-rabbitmq-$$"
  docker run -d --name "$rabbitmq" -p 127.0.0.1::5672 -e RABBITMQ_DEFAULT_USER=app -e RABBITMQ_DEFAULT_PASS=app \
    rabbitmq:4-alpine >/dev/null
  address="$(docker port "$rabbitmq" 5672/tcp | head -n 1)"
  # Three minutes: RabbitMQ boots slowly on a busy machine.
  deadline=$((SECONDS + 180))
  # As the server's user: a check by root that comes first creates the Erlang
  # cookie, and the server cannot read it.
  until docker exec -u rabbitmq "$rabbitmq" rabbitmq-diagnostics -q check_port_connectivity >/dev/null 2>&1; do
    if ((SECONDS > deadline)); then echo "RabbitMQ did not start" >&2; return 1; fi
    sleep 0.5
  done
  (cd "$TMP/$name" && RABBITMQ_URL="amqp://app:app@$address/" python3 "$ROOT/tests/contract/error_tracking.py" --jobs \
    --worker ./worker --scheduler ./scheduler --stop-queue "docker stop $rabbitmq" "$PORT") \
    >"$TMP/$name.json" 2>>"$TMP/$name.log" || { cat "$TMP/$name.json" >&2; return 1; }
  cat "$TMP/$name.json"
  remove_rabbitmq
}

# add then remove must restore every file, .smokeforge.json included. Only the
# CLI's own backups in .smokeforge remain.
check_removable() {
  local name="$LANGUAGE-removable"
  generate "$name"
  rm -rf "${TMP:?}/$name-before"
  cp -a "$TMP/$name" "$TMP/$name-before"
  "$CLI_BIN" add "$SENTRY" --registry "$ROOT" --project-dir "$TMP/$name" >>"$TMP/$name.log" 2>&1
  if diff -rq "$TMP/$name-before" "$TMP/$name" >/dev/null; then
    echo "$STACK: adding $SENTRY changed nothing" >&2
    return 1
  fi
  "$CLI_BIN" remove "$SENTRY" --registry "$ROOT" --project-dir "$TMP/$name" >>"$TMP/$name.log" 2>&1
  # The CLI writes these two with its own layout, so their contents are compared.
  diff -r --exclude=.smokeforge --exclude=Cargo.toml --exclude=package.json "$TMP/$name-before" "$TMP/$name"
  python3 - "$TMP/$name-before" "$TMP/$name" <<'PY'
import json, pathlib, sys, tomllib

for name, parse in (("Cargo.toml", tomllib.loads), ("package.json", json.loads)):
    before, after = (pathlib.Path(root, name) for root in sys.argv[1:])
    if before.exists() and parse(before.read_text()) != parse(after.read_text()):
        sys.exit(f"{name} is not what it was before the feature was added")
PY
}

selected() { [[ " ${STEPS[*]} " == *" $1 "* ]]; }

for STACK in "${STACKS[@]}"; do
  LANGUAGE="${STACK%%/*}"
  prefix=""
  probe=/healthz
  if [[ "$LANGUAGE" == next ]]; then
    prefix=/api
    probe=/api/health
    export HOSTNAME=127.0.0.1
  fi
  if selected remove; then
    check_removable
    echo "$STACK: remove undoes add."
  fi
  if selected alone; then
    build "$LANGUAGE-alone" --feature "$SENTRY"
    track "$LANGUAGE-alone"
  fi
  if selected traces; then
    build "$LANGUAGE-traces" --feature "$SENTRY" --feature observability
    track "$LANGUAGE-traces" --traces
  fi
  # Next.js has no jobs.
  if selected jobs && [[ "$LANGUAGE" != next ]]; then check_jobs; fi
  if selected alone || selected traces || selected jobs; then
    echo "$STACK meets the error-tracking contract."
  fi
done

if ! selected alone && ! selected traces && ! selected jobs; then exit 0; fi

# Every stack is compared with the first one.
first="${STACKS[0]%%/*}"
for STACK in "${STACKS[@]:1}"; do
  for step in alone traces; do
    if selected "$step"; then
      diff -u "$TMP/$first-$step.json" "$TMP/${STACK%%/*}-$step.json"
    fi
  done
  if selected jobs && [[ "$first" != next && "$STACK" != next ]]; then
    diff -u "$TMP/$first-jobs.json" "$TMP/${STACK%%/*}-jobs.json"
  fi
  echo "$first and ${STACK%%/*} report errors identically."
done
