#!/usr/bin/env bash
# Checks trace propagation in a generated workspace with the observability
# feature: one request through the web app gives one trace that spans web and
# API, and a fetch to any other origin carries no trace headers. See
# contract/propagation.py. Hermetic at run time: no database, no collector.
# Needs python3, go, node with pnpm, and SMOKEFORGE_BIN.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
# PROPAGATION_WORKDIR keeps the generated workspace for a rerun.
TMP="${PROPAGATION_WORKDIR:-$(mktemp -d)}"
mkdir -p "$TMP"
trap 'status=$?; if [[ $status -ne 0 ]]; then tail -n 30 "$TMP"/*.log >&2 || true; fi; [[ -n "${PROPAGATION_WORKDIR:-}" ]] || rm -rf "$TMP"' EXIT
api="$TMP/workspace/apps/api"
web="$TMP/workspace/apps/web"

generate() {
  "$CLI_BIN" new "$TMP/workspace" --registry "$ROOT" --kind workspace --backend go/gin-flat --frontend next \
    --name Propagation --feature observability --var module_path=example.com/verify/propagation \
    --var package_manager=pnpm --no-input --no-git
  test -f "$api/docs/OBSERVABILITY.md"
  test -f "$web/docs/OBSERVABILITY.md"

  # Test-only routes, added to the generated copy and never to the template.
  mkdir -p "$web/src/app/api/contract/wrapped" "$web/src/app/api/contract/plain"
  cat >"$web/src/app/api/contract/calls.ts" <<'TS'
export async function callOut(): Promise<Response> {
  const api = await fetch(`${process.env.API_URL}/api/v1/ping`, { cache: "no-store" });
  await fetch(process.env.THIRD_PARTY_URL ?? "", { cache: "no-store" });

  return new Response(null, { status: api.status });
}
TS
  cat >"$web/src/app/api/contract/wrapped/route.ts" <<'TS'
import { withApi } from "@/lib/api/handler";
import { callOut } from "../calls";

export const GET = withApi("/api/contract/wrapped", callOut);
TS
  cat >"$web/src/app/api/contract/plain/route.ts" <<'TS'
import { headers } from "next/headers";
import { callOut } from "../calls";

export async function GET() {
  await headers();

  return callOut();
}
TS
  printf '#!/bin/sh\nexec node .next/standalone/server.js\n' >"$web/serve"
  chmod +x "$web/serve"
}

if [[ ! -d "$TMP/workspace" ]]; then
  generate >"$TMP/generate.log" 2>&1
fi
(cd "$api" && export GOWORK=off && go mod tidy && go build -o serve ./cmd/api) >"$TMP/api.log" 2>&1 &
api_build=$!
(cd "$web" && pnpm install --prefer-offline && pnpm build) >"$TMP/web.log" 2>&1
wait "$api_build"

python3 "$ROOT/tests/contract/propagation.py" "$web" "$api" 2>"$TMP/run.log"
echo "One request through the web app is one trace that spans web and API."
