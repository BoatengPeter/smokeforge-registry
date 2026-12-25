#!/usr/bin/env bash
# The Next.js and Electron templates carry the same UI rules (lint/ui-rules.mjs), each
# its own copy, because a generated project is self-contained. Only the project's
# paths and names, above the marker line, may differ.
# Needs nothing but diff and sed.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MARKER='// The rules. They use only the names above.'
next="$ROOT/templates/frontend/next/files/lint/ui-rules.mjs"
electron="$ROOT/templates/desktop/electron/files/lint/ui-rules.mjs"

for file in "$next" "$electron"; do
  if [[ ! -f "$file" ]] || [[ "$(grep -cxF "$MARKER" "$file")" != 1 ]]; then
    echo "$file must exist and contain this line once: $MARKER" >&2
    exit 1
  fi
done

rules() { sed "1,\\|^$MARKER\$|d" "$1"; }
if ! diff -u --label next --label electron <(rules "$next") <(rules "$electron"); then
  echo "The UI rules of the two templates differ. Make the same change in both files." >&2
  exit 1
fi
echo "ok  the Next.js and Electron UI rules agree"
