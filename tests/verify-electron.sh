#!/usr/bin/env bash
# Checks the UI rules and the date formatter of the Electron template: the rules agree
# with the Next.js copy, ESLint and the tests of both pass on every standalone and
# fullstack combination of features that CI generates, and an invalid locale or time
# zone stops the build and the development server. It also checks that an app cannot be
# packaged without the address of its API. verify-workspace.sh covers the
# workspace combinations. The verify-desktop job runs the full quality gate.
# Needs node, pnpm, and SMOKEFORGE_BIN.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

failed=0

# generate NAME ARGUMENT...
generate() {
  local name="$1"
  shift
  "$CLI_BIN" new "$TMP/$name" --registry "$ROOT" --name "Verify Electron" "$@" \
    --var bundle_id=com.example.verify --var package_manager=pnpm \
    --var api_url=http://localhost:8080 --no-input --no-git >"$TMP/$name.log" 2>&1 || {
    cat "$TMP/$name.log" >&2
    return 1
  }
}

echo "== the UI rules agree with the Next.js template"
"$ROOT/tests/check-ui-rules.sh" || failed=1

echo "== lint and UI tests: every combination of features that CI generates"
# A new combination in the verify-desktop job belongs here too.
standalone=(--kind desktop --stack desktop/electron --preset desktop)
generate desktop "${standalone[@]}"
generate desktop-ci "${standalone[@]}" --feature testing:e2e --feature ci:github
generate desktop-optional "${standalone[@]}" --feature auth:oauth-pkce --feature shell:tray
generate fullstack --kind fullstack --preset fullstack-api --backend go/gin-layered --frontend next \
  --desktop electron --feature state:zustand --var module_path=example.com/verify
"$ROOT/tests/lint-electron.sh" "$TMP"/{desktop,desktop-ci,desktop-optional,fullstack/apps/desktop} || failed=1

cd "$TMP/desktop"

echo "== the locale and the time zone reach the renderer"
if VITE_APP_LOCALE=en-GB VITE_APP_TIME_ZONE=Africa/Accra pnpm build >"$TMP/build.log" 2>&1 &&
  grep -rq 'Africa/Accra' out/renderer; then
  echo "ok  en-GB, Africa/Accra"
else
  cat "$TMP/build.log" >&2
  echo "The build with valid settings failed or ignored them" >&2
  failed=1
fi

echo "== an invalid locale or time zone stops the build and the development server"
for setting in VITE_APP_LOCALE=en_US VITE_APP_TIME_ZONE=Africa/Atlantis; do
  for script in build dev; do
    status=0
    env "$setting" timeout 60 pnpm "$script" >"$TMP/$script.log" 2>&1 || status=$?
    # A running development server ends in a timeout (124).
    if [[ "$status" == 0 || "$status" == 124 ]] || ! grep -q "Invalid environment.*${setting%%=*}" "$TMP/$script.log"; then
      cat "$TMP/$script.log" >&2
      echo "pnpm $script did not stop on $setting, or did not name it (status $status)" >&2
      failed=1
    else
      echo "ok  $script $setting"
    fi
  done
done

echo "== the app you package has the address of its API"
# The generated .env names this computer. An empty value wins over it.
for setting in DESKTOP_API_URL=http://localhost:8080 DESKTOP_API_URL=; do
  if env "$setting" timeout 60 pnpm package:dir >"$TMP/package.log" 2>&1 ||
    ! grep -q "Invalid environment.*DESKTOP_API_URL" "$TMP/package.log"; then
    cat "$TMP/package.log" >&2
    echo "pnpm package:dir did not stop on $setting, or did not name it" >&2
    failed=1
  else
    echo "ok  package:dir $setting"
  fi
done
# What `package` runs before electron-builder.
if npm_lifecycle_event=package DESKTOP_API_URL=https://api.example.com \
  node_modules/.bin/electron-vite build >"$TMP/package.log" 2>&1 &&
  grep -rq 'https://api.example.com' out/main; then
  echo "ok  https://api.example.com is in the app"
else
  cat "$TMP/package.log" >&2
  echo "The build with a public API address failed or ignored it" >&2
  failed=1
fi

[[ "$failed" == 0 ]] || exit 1
echo "All Electron UI checks passed."
