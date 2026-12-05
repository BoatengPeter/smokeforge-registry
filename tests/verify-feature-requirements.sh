#!/usr/bin/env bash
# Checks manifest feature requirements that are resolved per stack:
# ci requires testing:e2e on next and desktop/electron only.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:-}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

if [[ -z "$CLI_BIN" || ! -x "$CLI_BIN" ]]; then
  echo "SMOKEFORGE_BIN must point to an executable smokeforge binary" >&2
  exit 1
fi

generate() {
  local dir="$1"
  shift
  "$CLI_BIN" new "$TMP/$dir" --registry "$ROOT" --no-input --no-git "$@" >/dev/null
}

features() {
  python3 -c 'import json,sys; t=json.load(open(sys.argv[1]))["targets"]; print(" ".join(t[0]["features"]))' \
    "$TMP/$1/.smokeforge.json"
}

expect_e2e() {
  local dir="$1"
  if [[ " $(features "$dir") " != *" testing:e2e "* ]]; then
    echo "$dir: ci must add testing:e2e, got: $(features "$dir")" >&2
    exit 1
  fi
  if [[ ! -f "$TMP/$dir/playwright.config.ts" ]]; then
    echo "$dir: ci must generate playwright.config.ts" >&2
    exit 1
  fi
  echo "ok  $dir: ci adds testing:e2e"
}

expect_no_e2e() {
  local dir="$1"
  if [[ " $(features "$dir") " == *" testing:e2e "* ]]; then
    echo "$dir: testing:e2e must not be added, got: $(features "$dir")" >&2
    exit 1
  fi
  echo "ok  $dir: ci without e2e"
}

generate next --kind frontend --stack next --preset fullstack --feature docker --feature ci:github
expect_e2e next

generate electron --kind desktop --stack desktop/electron --preset desktop --feature ci:github
expect_e2e electron

generate go --kind backend --stack go/gin-layered --preset api --feature ci:github
expect_no_e2e go

generate egui --kind desktop --stack desktop/egui --preset desktop-egui --feature ci:github
expect_no_e2e egui
