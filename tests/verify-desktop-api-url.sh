#!/usr/bin/env bash
# In a generated egui or GPUI project: a release build that turns API mode on without
# an address must fail and name the setting. The build script decides, so nothing else
# has to compile.
#   tests/verify-desktop-api-url.sh <package>
# Needs cargo.
set -euo pipefail

package="${1:?usage: verify-desktop-api-url.sh <package>}"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT

for url in "" "api.example.com"; do
  if SMOKEFORGE_API_MODE=api SMOKEFORGE_API_URL="$url" cargo check --release -p "$package" >"$log" 2>&1 ||
    ! grep -q 'error.*SMOKEFORGE_API_URL' "$log"; then
    cat "$log" >&2
    echo "A release build with SMOKEFORGE_API_URL='$url' did not stop, or did not name the setting" >&2
    exit 1
  fi
  echo "ok  refused: '$url'"
done

# The addresses reach the program: the unit tests read them back.
SMOKEFORGE_API_MODE=api SMOKEFORGE_API_URL=https://api.example.com cargo test -p "$package" built_in_address
