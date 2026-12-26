#!/usr/bin/env bash
# Every stack ships CHANGELOG.md, FEATURES.md, and DEPLOYMENT.md, its agent files
# tell agents to keep them current, and every overlay adds to the last two. In
# generated projects every relative .md link resolves, FEATURES.md lists finished
# features only, and DEPLOYMENT.md names real settings and paths. That part needs
# SMOKEFORGE_BIN and is skipped without it; nothing is built, and no network is
# needed. Needs python3 with PyYAML.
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
  grep -qs '^| Feature | Status |' "$files/FEATURES.md" "$files/FEATURES.md.tmpl" ||
    fail "$stack: FEATURES.md needs the feature table"
  grep -qs '# Before you go live$' "$files/DEPLOYMENT.md.tmpl" ||
    fail "$stack: needs DEPLOYMENT.md, titled 'Before you go live'"

  for agent_file in AGENTS.md CLAUDE.md; do
    [[ -f "$files/$agent_file" ]] || agent_file+=.tmpl
    for document in CHANGELOG.md FEATURES.md DEPLOYMENT.md; do
      grep -q "($document)" "$files/$agent_file" || fail "$stack: $agent_file must link $document"
    done
  done
done < <(find "$ROOT/templates" -name template.yaml | sort)

# One checklist serves every kind of workspace.
for kind in mobile monorepo; do
  cmp "$ROOT"/templates/workspace/{fullstack,"$kind"}/files/DEPLOYMENT.md.tmpl || failed=1
done
for minio in "$ROOT"/overlays/backend/*/media/minio; do
  grep -q 'AGPL-3.0' "$minio/files/docs/MEDIA_MINIO.md" || fail "${minio#"$ROOT"/}: MEDIA_MINIO.md must name the AGPL-3.0"
done
"$ROOT/tests/check-deployment-docs.py" "$ROOT" || failed=1
"$ROOT/tests/check-skills.py" "$ROOT" || failed=1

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
ids=(--var bundle_id=com.example.links)
android=(--var application_id=com.example.links --var package_name=com.example.links)
everything=("${auth[@]}")
for feature in observability docker ci:github cache:redis queue:rabbitmq scheduler:leader dedupe:redis compression:gzip \
  search:meilisearch search-sync:rabbitmq media pagination sync:library error-tracking:sentry; do
  everything+=(--feature "$feature")
done
# With few features and with many: a document may link one that only another
# feature adds. Together they hold every feature on every stack.
mkdir "$TMP/projects"
pids=()
generate next-frontend --kind frontend --stack next --preset frontend "${web[@]}" & pids+=($!)
generate next-fullstack --kind frontend --stack next --preset fullstack --feature observability --feature docker \
  --feature ci:github --feature analytics:posthog --feature error-tracking:sentry "${web[@]}" & pids+=($!)
generate next-private --kind frontend --stack next --preset frontend --feature docker \
  --var search_visibility=private "${web[@]}" & pids+=($!)
for stack in go/gin-flat go/gin-layered go/gin-hexagonal go/gin-ddd rust/axum; do
  if [[ "$stack" == rust/* ]]; then variables=("${rust[@]}"); else variables=("${go[@]}"); fi
  generate "${stack//\//-}" --kind backend --stack "$stack" --preset api-custom "${variables[@]}" & pids+=($!)
  generate "${stack//\//-}-features" --kind backend --stack "$stack" --preset api-custom "${everything[@]}" \
    --feature backup:wal-g --feature media-provider:minio "${variables[@]}" & pids+=($!)
  generate "${stack//\//-}-variants" --kind backend --stack "$stack" --preset api-custom \
    --feature backup:pgbackrest --feature media-provider:r2 "${variables[@]}" & pids+=($!)
done
for pid in "${pids[@]}"; do wait "$pid"; done
pids=()
generate android --kind mobile --stack android/compose "${android[@]}" & pids+=($!)
generate ios --kind mobile --stack ios/swiftui "${ids[@]}" & pids+=($!)
generate electron --kind desktop --stack desktop/electron --preset desktop --feature auth:electron --feature ci:github \
  --feature shell:tray --feature sync:library-client "${ids[@]}" "${web[@]}" & pids+=($!)
generate electron-oauth --kind desktop --stack desktop/electron --preset desktop --feature auth:oauth-pkce \
  "${ids[@]}" "${web[@]}" & pids+=($!)
for stack in egui gpui; do
  generate "$stack" --kind desktop --stack "desktop/$stack" --preset "desktop-$stack" "${rust[@]}" "${ids[@]}" & pids+=($!)
  generate "$stack-ci" --kind desktop --stack "desktop/$stack" --preset "desktop-$stack" --feature ci:github \
    "${rust[@]}" "${ids[@]}" & pids+=($!)
done
generate fullstack --kind fullstack --backend go/gin-flat --frontend next "${everything[@]}" --feature auth:bff \
  --feature backup:wal-g --feature media-provider:minio "${go[@]}" "${web[@]}" & pids+=($!)
generate fullstack-rust --kind fullstack --backend rust/axum --frontend next "${auth[@]}" --feature auth:bff \
  "${rust[@]}" "${web[@]}" & pids+=($!)
generate fullstack-public --kind fullstack --backend go/gin-flat --frontend next --feature database:postgres --feature docker \
  --var search_visibility=public "${go[@]}" "${web[@]}" & pids+=($!)
generate fullstack-desktop --kind fullstack --preset fullstack-api --backend go/gin-layered --frontend next \
  --desktop electron "${go[@]}" "${web[@]}" "${ids[@]}" & pids+=($!)
generate fullstack-mobile --kind fullstack --backend go/gin-ddd --mobile android/compose --mobile ios/swiftui \
  "${auth[@]}" --feature docker --feature ci:github "${go[@]}" "${android[@]}" "${ids[@]}" & pids+=($!)
generate monorepo --kind workspace --preset workspace-api --backend go/gin-layered --frontend next --desktop electron \
  --mobile android/compose --mobile ios/swiftui "${go[@]}" "${web[@]}" "${android[@]}" "${ids[@]}" & pids+=($!)
generate monorepo-rust --kind workspace --backend rust/axum --desktop egui "${rust[@]}" "${web[@]}" "${ids[@]}" & pids+=($!)
generate monorepo-gpui --kind workspace --frontend next --desktop gpui "${rust[@]}" "${web[@]}" "${ids[@]}" & pids+=($!)
for pid in "${pids[@]}"; do wait "$pid"; done

"$ROOT/tests/check-doc-links.py" "$TMP"/projects/*
"$ROOT/tests/check-deployment-docs.py" "$ROOT" "$TMP"/projects/*
"$ROOT/tests/check-skills.py" "$ROOT" "$TMP"/projects/*

# A standalone web app is public and one in a workspace is private, unless
# search_visibility says otherwise.
"$ROOT/tests/check-search-visibility.py" public "$TMP"/projects/{next-frontend,next-fullstack,fullstack-public}
"$ROOT/tests/check-search-visibility.py" private \
  "$TMP"/projects/{next-private,fullstack,fullstack-rust,fullstack-desktop,monorepo,monorepo-gpui}

# The checker must notice each kind of drift. Every change below breaks one thing.
mkdir "$TMP/drift"
drift() {
  local description="$1" project="$TMP/projects/$2" file="$3" change="$4" copy="$TMP/drift/${1// /-}"
  mkdir "$copy"
  tar -C "$project" --exclude=.agents --exclude=.claude -cf - . | tar -C "$copy" -xf -
  sed -i "$change" "$copy/$file"
  if cmp -s "$copy/$file" "$project/$file"; then
    echo "The drift test changed nothing: $description" >&2
    return 1
  fi
  if "$ROOT/tests/check-deployment-docs.py" "$ROOT" "$copy" 2>/dev/null; then
    echo "The deployment check accepted drift: $description" >&2
    return 1
  fi
}
pids=()
drift "a renamed Go setting" go-gin-flat-features internal/config/config.go 's/"SEARCH_API_KEY/"SEARCH_KEY/' & pids+=($!)
drift "a renamed Rust setting" rust-axum-features src/config.rs 's/trusted_proxies/trusted_hops/g' & pids+=($!)
drift "a setting gone from .env.example" next-fullstack .env.example '/BETTER_AUTH_SECRET=/d' & pids+=($!)
drift "a setting renamed in one app of a workspace" fullstack apps/web/src/server/error-tracking/settings.ts 's/SENTRY_DSN/SENTRY_URL/g' & pids+=($!)
drift "an item without a check" ios DEPLOYMENT.md '0,/Check:/s/Check:/See:/' & pids+=($!)
drift "a planned feature" android FEATURES.md 's/| done |/| planned |/' & pids+=($!)
drift "a document that is gone" electron DEPLOYMENT.md 's#docs/PACKAGING.md#docs/PACKING.md#' & pids+=($!)
drift "a heading that is gone" go-gin-ddd-features docs/API.md 's/^## Behind a load balancer or proxy/## Proxies/' & pids+=($!)
for pid in "${pids[@]}"; do wait "$pid"; done

# `add` puts items and a row in, and `remove` takes exactly those out again.
round="$TMP/projects/go-gin-flat"
for file in DEPLOYMENT.md FEATURES.md; do cp "$round/$file" "$TMP/$file.before"; done
"$SMOKEFORGE_BIN" add cache:redis --project-dir "$round" --registry "$ROOT" >"$TMP/round.log" 2>&1 || { cat "$TMP/round.log" >&2; exit 1; }
grep -q '^### Redis' "$round/DEPLOYMENT.md"
grep -q '^| Redis cache | done |' "$round/FEATURES.md"
"$SMOKEFORGE_BIN" remove cache:redis --project-dir "$round" --registry "$ROOT" >"$TMP/round.log" 2>&1 || { cat "$TMP/round.log" >&2; exit 1; }
for file in DEPLOYMENT.md FEATURES.md; do diff "$TMP/$file.before" "$round/$file"; done

echo "All agent document checks passed."
