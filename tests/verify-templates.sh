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

# Generated projects run `golangci-lint run ./...` in `make ci`; keep them clean
# against their own .golangci.yml with the version their CI pins.
GOLANGCI_LINT="${GOLANGCI_LINT_BIN:-golangci-lint}"
if ! command -v "$GOLANGCI_LINT" >/dev/null 2>&1; then
  echo "golangci-lint v2.11.0 is required (set GOLANGCI_LINT_BIN to override)" >&2
  exit 1
fi

stacks=(
  go/gin-flat
  go/gin-layered
  go/gin-hexagonal
  go/gin-ddd
)

run_generated_checks() {
  local project="$1"
  echo "  install/test/vet/build"
  if ! grep -qx 'APP_GIN_MODE=auto' "$project/.env"; then
    echo "  generated .env must set APP_GIN_MODE, not GIN_MODE" >&2
    return 1
  fi
  if grep -q '^GIN_MODE=' "$project/.env"; then
    echo "  generated .env must not export GIN_MODE to Gin" >&2
    return 1
  fi
  if make -s -C "$project" help | grep -q 'smokeforge:'; then
    echo "  make help prints template markers" >&2
    return 1
  fi
  for doc in docs/README.md docs/ARCHITECTURE.md docs/API.md; do
    if [[ ! -f "$project/$doc" ]]; then
      echo "  generated docs are missing: $doc" >&2
      return 1
    fi
  done
  python3 - "$project" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
missing = []
for document in [root / "README.md", *sorted((root / "docs").glob("*.md"))]:
    text = re.sub(r"```.*?```", "", document.read_text(), flags=re.S)
    text = re.sub(r"`[^`]*`", "", text)
    for target in re.findall(r"\]\(([^)]+)\)", text):
        if "://" in target or target.startswith("#") or " " in target:
            continue
        path = target.split("#", 1)[0]
        if path and not (document.parent / path).resolve().exists():
            missing.append(f"{document.relative_to(root)} -> {target}")
if missing:
    print("  broken documentation links:", file=sys.stderr)
    for item in missing:
        print(f"    {item}", file=sys.stderr)
    sys.exit(1)
PY
  (cd "$project" && GOWORK=off make install && GOWORK=off go test ./... && GOWORK=off go vet ./... && GOWORK=off go build ./...)
  run_database_tests "$project"
  echo "  golangci-lint (generated .golangci.yml)"
  (cd "$project" && GOWORK=off "$GOLANGCI_LINT" run ./...)
  assert_auth_boundaries "$project"
}

# Integration tests need TEST_DATABASE_URL; CI always sets it.
run_database_tests() {
  local project="$1"

  if [[ -z "${TEST_DATABASE_URL:-}" || ! -d "$project/internal/database" ]]; then
    return
  fi

  echo "  integration tests"
  (cd "$project" && GOWORK=off go test -race -tags integration ./internal/database/... )
  if [[ -d "$project/internal/library" ]]; then
    (cd "$project" && GOWORK=off go test -race -tags integration ./internal/library)
  fi
  if [[ -d "$project/internal/auth/totp" ]]; then
    (cd "$project" && GOWORK=off go test -race -tags integration ./internal/auth/totp)
  fi
}

assert_auth_boundaries() {
  local project="$1"

  if [[ ! -d "$project/internal/auth" ]]; then
    return
  fi

  local imports
  imports="$(cd "$project" && GOWORK=off go list -f '{{join .Imports "\n"}}' ./internal/auth)"

  if printf '%s\n' "$imports" | grep -Eq '^(net/http|net/smtp|github.com/gin-gonic/gin|github.com/markbates/goth|github.com/gorilla/sessions|github.com/jackc/pgx)'; then
    echo "  auth core imports transport or infrastructure" >&2
    return 1
  fi
}

for stack in "${stacks[@]}"; do
  slug="${stack//\//-}"
  target="$TMP/$slug-minimal"
  echo "== $stack / api-custom"
  "$CLI_BIN" new "$target" \
    --registry "$ROOT" \
    --kind backend \
    --stack "$stack" \
    --name "Verify ${stack//\//-} base" \
    --preset api-custom \
    --var "module_path=example.com/verify/$slug/minimal" \
    --var http_port=8080 \
    --no-input --no-git
  run_generated_checks "$target"
done

for stack in "${stacks[@]}"; do
  slug="${stack//\//-}"
  target="$TMP/$slug-full"
  echo "== $stack / api + TOTP + Docker + CI"
  "$CLI_BIN" new "$target" \
    --registry "$ROOT" \
    --kind backend \
    --stack "$stack" \
    --name "Verify ${stack//\//-} full" \
    --preset api \
    --feature totp \
    --feature cache:redis \
    --feature queue:rabbitmq \
    --feature scheduler:leader \
    --feature dedupe:redis \
    --feature compression:gzip \
    --feature media \
    --feature media-provider:minio \
    --feature search:meilisearch \
    --feature search-sync:rabbitmq \
    --feature pagination \
    --feature sync:library \
    --feature observability \
    --feature error-tracking:sentry \
    --feature backup:wal-g \
    --feature docker \
    --feature ci:github \
    --var "module_path=example.com/verify/$slug/full" \
    --var http_port=8080 \
    --no-input --no-git
  run_generated_checks "$target"
  if command -v docker >/dev/null 2>&1; then
    compose_files=(-f compose.yaml)
    if [[ -f "$target/compose.override.yaml" ]]; then
      compose_files+=(-f compose.override.yaml)
    fi
    for override in "$target"/compose.override.*.yaml; do
      if [[ -e "$override" ]]; then
        compose_files+=(-f "$(basename "$override")")
      fi
    done
    services="$(cd "$target" && docker compose "${compose_files[@]}" config --services)"
    for service in api db migrate redis rabbitmq worker scheduler minio minio-init imgproxy nginx search; do
      if ! grep -qx "$service" <<<"$services"; then
        echo "  compose stack is missing service: $service" >&2
        exit 1
      fi
    done
    (cd "$target" && docker compose "${compose_files[@]}" config >/dev/null)
  fi
  if [[ ! -f "$target/docs/SEARCH.md" || ! -f "$target/docs/SEARCH_SYNC.md" || ! -f "$target/docs/PAGINATION.md" ]]; then
    echo "  search/pagination documentation is missing" >&2
    exit 1
  fi
done

echo "== monitoring files"
for stack in "${stacks[@]}"; do
  for features in "observability" "backup:wal-g" "backup:pgbackrest" "observability docker" \
    "observability backup:wal-g docker" "observability backup:pgbackrest docker"; do
    target="$TMP/monitoring-${stack//\//-}-${features//[ :]/-}"
    arguments=()
    for feature in $features; do
      if [[ "$feature" == backup:* ]]; then
        arguments+=(--feature database:postgres --feature "$feature")
      else
        arguments+=(--feature "$feature")
      fi
    done
    "$CLI_BIN" new "$target" --registry "$ROOT" --kind backend --stack "$stack" \
      --name "Verify monitoring" --preset api-custom "${arguments[@]}" \
      --var module_path=example.com/verify/monitoring --var http_port=8080 \
      --no-input --no-git >/dev/null
    # shellcheck disable=SC2086 # one argument per feature
    "$ROOT/tests/check-monitoring-files.sh" "$target" $features
  done
done

echo "== default backend preset"
target="$TMP/go-gin-layered-default"
"$CLI_BIN" new "$target" \
  --registry "$ROOT" \
  --kind backend \
  --stack go/gin-layered \
  --name "Verify default backend preset" \
  --var module_path=example.com/verify/default \
  --var http_port=8080 \
  --no-input --no-git
if [[ ! -d "$target/internal/database" || ! -d "$target/internal/auth" ]]; then
  echo "  default backend preset must include database and auth" >&2
  exit 1
fi
run_generated_checks "$target"

echo "== database-only overlay"
target="$TMP/go-gin-layered-db"
"$CLI_BIN" new "$target" \
  --registry "$ROOT" \
  --kind backend \
  --stack go/gin-layered \
  --name "Verify database only" \
  --preset api-custom \
  --feature database:postgres \
  --var module_path=example.com/verify/database \
  --var http_port=8080 \
  --no-input --no-git
run_generated_checks "$target"

echo "== observability-only overlay"
target="$TMP/go-gin-hexagonal-observability"
"$CLI_BIN" new "$target" \
  --registry "$ROOT" \
  --kind backend \
  --stack go/gin-hexagonal \
  --name "Verify observability only" \
  --preset api-custom \
  --feature observability \
  --var module_path=example.com/verify/observability \
  --var http_port=8080 \
  --no-input --no-git
if [[ ! -f "$target/docs/OBSERVABILITY.md" || ! -f "$target/internal/telemetry/telemetry.go" ]]; then
  echo "  observability overlay files are missing" >&2
  exit 1
fi
if ! grep -q '^OTEL_EXPORTER_OTLP_ENDPOINT=$' "$target/.env.example"; then
  echo "  .env.example must leave OTEL_EXPORTER_OTLP_ENDPOINT empty (export off)" >&2
  exit 1
fi
run_generated_checks "$target"

echo "== cache-only overlay"
target="$TMP/go-gin-layered-cache"
"$CLI_BIN" new "$target" \
  --registry "$ROOT" \
  --kind backend \
  --stack go/gin-layered \
  --name "Verify cache only" \
  --preset api-custom \
  --feature cache:redis \
  --var module_path=example.com/verify/cache \
  --var http_port=8080 \
  --no-input --no-git
run_generated_checks "$target"
if [[ ! -f "$target/docs/CACHE.md" ]]; then
  echo "  cache documentation is missing" >&2
  exit 1
fi
if command -v docker >/dev/null 2>&1; then
  (cd "$target" && docker compose -f compose.cache.yaml config >/dev/null)
fi

echo "== queue-only overlay"
target="$TMP/go-gin-layered-queue"
"$CLI_BIN" new "$target" \
  --registry "$ROOT" \
  --kind backend \
  --stack go/gin-layered \
  --name "Verify queue only" \
  --preset api-custom \
  --feature queue:rabbitmq \
  --var module_path=example.com/verify/queue \
  --var http_port=8080 \
  --no-input --no-git
run_generated_checks "$target"
if [[ ! -f "$target/docs/QUEUE.md" || ! -f "$target/cmd/worker/main.go" || ! -f "$target/cmd/scheduler/main.go" ]]; then
  echo "  queue worker/scheduler files are missing" >&2
  exit 1
fi
if command -v docker >/dev/null 2>&1; then
  (cd "$target" && docker compose -f compose.queue.yaml config >/dev/null)
fi

echo "== media R2 overlay"
target="$TMP/go-gin-layered-media-r2"
"$CLI_BIN" new "$target" \
  --registry "$ROOT" \
  --kind backend \
  --stack go/gin-layered \
  --name "Verify media R2" \
  --preset api \
  --feature media \
  --feature media-provider:r2 \
  --var module_path=example.com/verify/media-r2 \
  --var http_port=8080 \
  --no-input --no-git
run_generated_checks "$target"
for doc in docs/MEDIA.md docs/MEDIA_R2.md; do
  if [[ ! -f "$target/$doc" ]]; then
    echo "  media documentation is missing: $doc" >&2
    exit 1
  fi
done
if [[ -d "$target/internal/media/imgproxy" ]]; then
  echo "  R2 must not include imgproxy" >&2
  exit 1
fi
if compgen -G "$target/compose.media.yaml" >/dev/null; then
  echo "  R2 must not include the MinIO compose stack" >&2
  exit 1
fi

echo "== generated code drift check"
target="$TMP/go-gin-layered-full"
{
  find "$target" -maxdepth 1 -type f -name '*.go' -print0
  find "$target/internal" "$target/cmd" -type f \( -name '*.go' -o -name '*.sql' -o -name '*.yaml' \) -print0
} | sort -z | xargs -0 sha256sum >"$TMP/before.sha"
(cd "$target" && make generate >/dev/null)
{
  find "$target" -maxdepth 1 -type f -name '*.go' -print0
  find "$target/internal" "$target/cmd" -type f \( -name '*.go' -o -name '*.sql' -o -name '*.yaml' \) -print0
} | sort -z | xargs -0 sha256sum >"$TMP/after.sha"
diff -u "$TMP/before.sha" "$TMP/after.sha"

echo "All Go template checks passed."
