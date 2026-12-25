#!/usr/bin/env bash
# Lints, type-checks, and tests a generated Next.js app with the features that add
# unit tests of their own: observability, error tracking, and the auth BFF. The
# production build is covered by verify-contract.sh and verify-telemetry.sh.
# Needs node, pnpm, and SMOKEFORGE_BIN.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

"$CLI_BIN" new "$TMP/next" --registry "$ROOT" --kind frontend --stack next --name "Verify Next" \
  --preset frontend --feature observability --feature error-tracking:sentry --feature auth:bff \
  --var package_manager=pnpm --no-input --no-git
test -f "$TMP/next/src/server/observability/resource-attributes.test.ts"

cd "$TMP/next"
pnpm install --no-frozen-lockfile
pnpm lint
pnpm test
pnpm typecheck
echo "All Next.js template checks passed."
