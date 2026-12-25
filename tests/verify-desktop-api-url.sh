#!/usr/bin/env bash
# In a generated egui or GPUI project: a release build that turns API mode on without
# an address must fail and name the setting, and an address given at build time must be
# in the program. The build script decides, so nothing else has to compile first.
#   tests/verify-desktop-api-url.sh <package>
# Needs cargo and python3.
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

# An installed app gets no environment, so the address must be in the program: build
# with it, then run without it.
program="$(SMOKEFORGE_API_MODE=api SMOKEFORGE_API_URL=https://api.example.com \
  cargo test -p "$package" --lib --no-run --message-format=json 2>"$log" |
  python3 -c '
import json, sys
found = [message.get("executable") for message in map(json.loads, sys.stdin) if message.get("reason") == "compiler-artifact"]
print([path for path in found if path][-1])')" || { cat "$log" >&2; exit 1; }
"$program" built_in_address | tee "$log"
grep -q ' 1 passed' "$log"
