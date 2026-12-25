#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:-}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

if [[ -z "$CLI_BIN" || ! -x "$CLI_BIN" ]]; then
  echo "SMOKEFORGE_BIN must point to an executable smokeforge binary" >&2
  exit 1
fi

check_root() {
  local project="$1"

  for file in AGENTS.md CLAUDE.md CONTEXT.md CONTEXT-MAP.md README.md Makefile skills-lock.json docs/CLIENTS.md docs/ENVIRONMENTS.md docs/INTEGRATION.md docs/SKILLS.md docs/TESTING.md; do
    test -f "$project/$file"
  done

  for skill in workspace-orchestration api-contract cross-client-testing; do
    test -f "$project/.agents/skills/$skill/SKILL.md"
    test -f "$project/.claude/skills/$skill/SKILL.md"
  done

  grep -q 'workspace-orchestration' "$project/AGENTS.md"
  grep -q 'api-contract' "$project/AGENTS.md"
  grep -q 'cross-client-testing' "$project/AGENTS.md"
  python3 - "$project/skills-lock.json" <<'PY'
import json
import sys
json.load(open(sys.argv[1], encoding="utf-8"))
PY
}

check_absent() {
  local project="$1"
  shift

  for app in "$@"; do
    test ! -d "$project/apps/$app"
  done
}

# `! grep` never fails under `set -e`, so negative checks go through refute.
refute() {
  if "$@"; then
    echo "unexpected match: $*" >&2
    exit 1
  fi
}

# Root CI renders exactly the jobs for the selected targets.
check_jobs() {
  local workflow="$1/.github/workflows/ci.yml"
  shift
  local want actual
  want="$(printf '%s\n' "$@" | sort | tr '\n' ' ')"
  actual="$(awk '/^jobs:/ {in_jobs = 1; next} /^[^ ]/ {in_jobs = 0} in_jobs && /^  [a-z][a-z-]*:$/ {gsub(/[ :]/, ""); print}' "$workflow" | sort | tr '\n' ' ')"
  if [[ "$actual" != "$want" ]]; then
    echo "$workflow jobs = [$actual], want [$want]" >&2
    exit 1
  fi
}

check_make_target() {
  local project="$1"
  shift

  (cd "$project" && make -n ci >/dev/null)
  for target in "$@"; do
    grep -q "^$target:" "$project/Makefile"
  done
}

echo "== workspace: API + web + desktop + Android + iOS"
all="$TMP/all"
"$CLI_BIN" new "$all" \
  --registry "$ROOT" \
  --kind workspace \
  --backend go/gin-layered \
  --frontend next \
  --desktop electron \
  --mobile android/compose \
  --mobile ios/swiftui \
  --name "Verify Workspace All" \
  --var module_path=example.com/workspace \
  --var package_manager=pnpm \
  --var application_id=com.example.workspace \
  --var package_name=com.example.workspace \
  --var api_base_url=http://10.0.2.2:8080 \
  --var bundle_id=com.example.workspace \
  --var ios_api_base_url=http://127.0.0.1:8080 \
  --var api_url=http://localhost:8080 \
  --no-input --no-git
check_root "$all"
for app in api web desktop android ios; do
  test -d "$all/apps/$app"
done
test -f "$all/.github/workflows/ci.yml"
check_jobs "$all" api web electron android ios
grep -q 'actions/setup-go@' "$all/.github/workflows/ci.yml"
refute grep -q 'hashFiles' "$all/.github/workflows/ci.yml"
grep -q 'apps/api/AGENTS.md' "$all/AGENTS.md"
grep -q 'apps/web/AGENTS.md' "$all/AGENTS.md"
grep -q 'apps/desktop/AGENTS.md' "$all/AGENTS.md"
check_make_target "$all" api-dev web-dev desktop-dev mobile-build

echo "== workspace: API + egui, no web"
desktop="$TMP/desktop"
"$CLI_BIN" new "$desktop" \
  --registry "$ROOT" \
  --kind workspace \
  --backend rust/axum \
  --desktop egui \
  --name "Verify Workspace Desktop" \
  --var crate_name=verify_workspace \
  --var http_port=8080 \
  --var package_manager=pnpm \
  --var bundle_id=com.example.workspace \
  --var api_url=http://localhost:8080 \
  --no-input --no-git
check_root "$desktop"
check_absent "$desktop" web android ios
check_jobs "$desktop" api rust-desktop
grep -q 'dtolnay/rust-toolchain' "$desktop/.github/workflows/ci.yml"
refute grep -q 'setup-go' "$desktop/.github/workflows/ci.yml"
grep -q 'desktop-dev:' "$desktop/Makefile"
refute grep -q '^web-dev:' "$desktop/Makefile"
check_make_target "$desktop" api-dev desktop-dev

echo "== workspace: client only, web + iOS"
client="$TMP/client"
"$CLI_BIN" new "$client" \
  --registry "$ROOT" \
  --kind workspace \
  --frontend next \
  --mobile ios/swiftui \
  --feature ci:github \
  --name "Verify Workspace Client" \
  --var package_manager=pnpm \
  --var bundle_id=com.example.workspace \
  --var ios_api_base_url=http://127.0.0.1:8080 \
  --no-input --no-git
check_root "$client"
check_absent "$client" api desktop android
check_jobs "$client" web ios
refute grep -q 'apps/api/AGENTS.md' "$client/AGENTS.md"
refute grep -q 'api-dev:' "$client/Makefile"
grep -q 'web-dev:' "$client/Makefile"
grep -q 'mobile-build:' "$client/Makefile"
check_make_target "$client" web-dev mobile-build

echo "== workspace: API only"
api="$TMP/api"
"$CLI_BIN" new "$api" \
  --registry "$ROOT" \
  --kind workspace \
  --backend go/gin-layered \
  --name "Verify Workspace API" \
  --var module_path=example.com/workspace \
  --var package_manager=pnpm \
  --no-input --no-git
check_root "$api"
check_absent "$api" web desktop android ios
grep -q 'api-dev:' "$api/Makefile"
check_make_target "$api" api-dev

echo "== workspace: hexagonal API + web + Electron with sync, BFF, Docker, CI"
shape="$TMP/shape"
"$CLI_BIN" new "$shape" \
  --registry "$ROOT" \
  --kind workspace \
  --backend go/gin-hexagonal \
  --frontend next \
  --desktop electron \
  --feature database:postgres --feature auth:jwt --feature totp \
  --feature pagination --feature auth:bff --feature auth:electron \
  --feature sync:library --feature sync:library-client \
  --feature storage:sqlite --feature data:tanstack-query \
  --feature state:zustand --feature docker --feature ci:github \
  --name "Verify Workspace Shape" \
  --var module_path=example.com/shape \
  --var package_manager=npm \
  --var bundle_id=com.example.shape \
  --var api_url=http://localhost:8080 \
  --no-input --no-git
check_root "$shape"
check_jobs "$shape" api web electron
# auth:bff completes the sign-in that totp interrupts, on the same API route.
test -f "$shape/apps/web/src/app/api/auth/login/totp/route.ts"
test -f "$shape/apps/web/src/components/auth/second-factor-form.tsx"
grep -q '/api/v1/auth/login/totp' "$shape/apps/web/src/app/api/auth/login/totp/route.ts"
grep -q '/api/v1/auth/login/totp' "$shape/apps/api/internal/auth/http/openapi.yaml"
refute grep -q 'pnpm/action-setup' "$shape/.github/workflows/ci.yml"

echo "== fullstack root: API + web + Android, CI"
fullstack="$TMP/fullstack"
"$CLI_BIN" new "$fullstack" \
  --registry "$ROOT" \
  --kind fullstack --preset fullstack-api \
  --backend go/gin-layered \
  --frontend next \
  --mobile android/compose \
  --name "Verify Fullstack Android" \
  --var module_path=example.com/fullstack \
  --var package_manager=pnpm \
  --var application_id=com.example.fullstack \
  --var package_name=com.example.fullstack \
  --var api_base_url=http://10.0.2.2:8080 \
  --no-input --no-git
check_jobs "$fullstack" api web mobile

echo "== mobile root: Rust API + iOS, CI"
mobile="$TMP/mobile"
"$CLI_BIN" new "$mobile" \
  --registry "$ROOT" \
  --kind fullstack --preset mobile-api \
  --backend rust/axum \
  --mobile ios/swiftui \
  --name "Verify Mobile iOS" \
  --var crate_name=verify_mobile \
  --var http_port=8080 \
  --var package_manager=pnpm \
  --var bundle_id=com.example.mobile \
  --var ios_api_base_url=http://127.0.0.1:8080 \
  --no-input --no-git
check_jobs "$mobile" api ios

echo "== monitoring files: Next.js, fullstack, monorepo"
for features in "observability" "observability docker"; do
  web="$TMP/monitoring-web-${features// /-}"
  arguments=()
  for feature in $features; do arguments+=(--feature "$feature"); done
  "$CLI_BIN" new "$web" --registry "$ROOT" --kind frontend --stack next --preset frontend \
    "${arguments[@]}" --name "Verify Monitoring" --var package_manager=pnpm --no-input --no-git
  # shellcheck disable=SC2086 # one argument per feature
  "$ROOT/tests/check-monitoring-files.sh" "$web" $features
done
for backend in go/gin-layered rust/axum; do
  case "$backend" in
    go/*) variables=(--var module_path=example.com/monitoring) ;;
    *) variables=(--var crate_name=verify_monitoring) ;;
  esac
  for kind in fullstack workspace; do
    project="$TMP/monitoring-$kind-${backend%%/*}"
    "$CLI_BIN" new "$project" --registry "$ROOT" --kind "$kind" --backend "$backend" --frontend next \
      --feature database:postgres --feature observability --feature docker --name "Verify Monitoring" \
      "${variables[@]}" --var http_port=8080 --var package_manager=pnpm --no-input --no-git
    for app in api web; do
      "$ROOT/tests/check-monitoring-files.sh" "$project/apps/$app" observability
    done
  done
  # One stack at the root serves both apps, so the root Makefile must merge it.
  project="$TMP/monitoring-fullstack-${backend%%/*}"
  grep -q 'file: apps/api/compose.observability.yaml' "$project/compose.override.observability.yaml"
  grep -q 'wildcard compose.override.\*.yaml' "$project/Makefile"
done

echo "== ESLint on the web apps"
webs=("$TMP"/monitoring-web-*)
for web in "$TMP"/*/apps/web; do webs+=("$web"); done
"$ROOT/tests/lint-next.sh" "${webs[@]}"

echo "== ESLint and the UI tests on the Electron apps"
"$ROOT/tests/lint-electron.sh" "$all/apps/desktop" "$shape/apps/desktop"

echo "== workflow contract and actionlint"
"$ROOT/tests/check-workflows.sh" "$all" "$desktop" "$client" "$shape" "$fullstack" "$mobile"

echo "Workspace template checks passed."
