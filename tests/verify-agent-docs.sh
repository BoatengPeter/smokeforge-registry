#!/usr/bin/env bash
# Every stack ships CHANGELOG.md and FEATURES.md, and its agent files tell
# agents to keep them current. Static: needs no CLI and no network.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
failed=0

fail() {
  echo "  $1" >&2
  failed=1
}

while IFS= read -r template; do
  files="$(dirname "$template")/files"
  stack="${files#"$ROOT"/templates/}"

  grep -q '^## \[Unreleased\]' "$files/CHANGELOG.md" 2>/dev/null || fail "$stack: CHANGELOG.md needs an [Unreleased] section"
  grep -q '^| Feature | Status |' "$files/FEATURES.md" 2>/dev/null || fail "$stack: FEATURES.md needs the feature table"

  for agent_file in AGENTS.md CLAUDE.md; do
    for document in CHANGELOG.md FEATURES.md; do
      grep -q "($document)" "$files/$agent_file" || fail "$stack: $agent_file must link $document"
    done
  done
done < <(find "$ROOT/templates" -name template.yaml | sort)

if [[ "$failed" -ne 0 ]]; then
  echo "Agent document checks failed." >&2
  exit 1
fi

echo "All agent document checks passed."
