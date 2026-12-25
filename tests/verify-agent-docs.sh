#!/usr/bin/env bash
# Every stack ships CHANGELOG.md and FEATURES.md, and its agent files tell
# agents to keep them current. Every relative .md link in a generated project
# resolves. The link check generates projects when SMOKEFORGE_BIN is set and is
# skipped otherwise; nothing is built, and no network is needed.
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

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# The link checker must accept good links and catch a broken one.
mkdir -p "$TMP/links/docs"
printf '[docs](docs/GUIDE.md#start)\n[web](https://example.com/NONE.md)\n```md\n[sample](NONE.md)\n```\n' >"$TMP/links/README.md"
printf '[home](../README.md)\n' >"$TMP/links/docs/GUIDE.md"
"$ROOT/tests/check-doc-links.py" "$TMP/links"
for link in '[gone](MISSING.md)' '[`code`](docs/MISSING.md)' '[ref]: MISSING.md'; do
  printf '%s\n' "$link" >"$TMP/links/BROKEN.md"
  if "$ROOT/tests/check-doc-links.py" "$TMP/links" 2>/dev/null; then
    echo "The link check accepted a broken link: $link" >&2
    exit 1
  fi
done

if [[ -z "${SMOKEFORGE_BIN:-}" ]]; then
  echo "Static agent document checks passed. Link check of generated projects skipped: SMOKEFORGE_BIN is not set."
  exit 0
fi

generate() {
  local name="$1"
  shift
  "$SMOKEFORGE_BIN" new "$TMP/projects/$name" --registry "$ROOT" --name "Verify Links" \
    --no-input --no-git "$@" >"$TMP/$name.log" 2>&1 || {
    echo "generating $name failed" >&2
    cat "$TMP/$name.log" >&2
    return 1
  }
}

go=(--var module_path=example.com/links)
rust=(--var crate_name=verify_links)
web=(--var package_manager=pnpm)
auth=(--feature database:postgres --feature auth:jwt --feature totp)
# With few features and with many: a document may link one that only another
# feature adds.
mkdir "$TMP/projects"
pids=()
generate next-frontend --kind frontend --stack next --preset frontend "${web[@]}" & pids+=($!)
generate next-fullstack --kind frontend --stack next --preset fullstack --feature observability --feature docker \
  --feature ci:github --feature analytics:posthog --feature error-tracking:sentry "${web[@]}" & pids+=($!)
for stack in go/gin-flat go/gin-layered go/gin-hexagonal go/gin-ddd rust/axum; do
  if [[ "$stack" == rust/* ]]; then variables=("${rust[@]}"); else variables=("${go[@]}"); fi
  generate "${stack//\//-}" --kind backend --stack "$stack" --preset api-custom "${variables[@]}" & pids+=($!)
  generate "${stack//\//-}-features" --kind backend --stack "$stack" --preset api-custom "${auth[@]}" \
    --feature observability --feature docker --feature ci:github --feature backup:wal-g --feature cache:redis \
    --feature queue:rabbitmq --feature search:meilisearch --feature media --feature pagination \
    --feature error-tracking:sentry "${variables[@]}" & pids+=($!)
done
generate fullstack --kind fullstack --backend go/gin-flat --frontend next "${auth[@]}" --feature auth:bff \
  --feature observability "${go[@]}" "${web[@]}" & pids+=($!)
generate fullstack-rust --kind fullstack --backend rust/axum --frontend next "${auth[@]}" --feature auth:bff \
  "${rust[@]}" "${web[@]}" & pids+=($!)
generate fullstack-desktop --kind fullstack --preset fullstack-api --backend go/gin-layered --frontend next \
  --desktop electron "${go[@]}" "${web[@]}" --var bundle_id=com.example.links & pids+=($!)
generate monorepo --kind workspace --backend go/gin-layered --frontend next --desktop electron \
  --mobile android/compose --mobile ios/swiftui "${go[@]}" "${web[@]}" \
  --var application_id=com.example.links --var package_name=com.example.links \
  --var bundle_id=com.example.links & pids+=($!)
generate monorepo-rust --kind workspace --backend rust/axum --desktop egui "${rust[@]}" "${web[@]}" \
  --var bundle_id=com.example.links & pids+=($!)
generate monorepo-gpui --kind workspace --frontend next --desktop gpui "${rust[@]}" "${web[@]}" \
  --var bundle_id=com.example.links & pids+=($!)
for pid in "${pids[@]}"; do wait "$pid"; done

"$ROOT/tests/check-doc-links.py" "$TMP"/projects/*

echo "All agent document checks passed."
