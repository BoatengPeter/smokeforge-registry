#!/usr/bin/env bash
# Checks the monitoring files the observability and backup overlays ship:
# Prometheus accepts the rules, their promtool unit tests pass
# (observability/*.test.yaml), the copies in the Go, Rust, and Next.js overlays are
# identical, as are those of the two backup variants, and the image's own
# configuration is still what they restate. Needs
# docker, but no smokeforge binary.
#
# PROMTOOL=/path/to/promtool runs that binary instead of the one in the image, and
# skips the comparison with the image's configuration. It needs no docker. Use the
# Prometheus version the pinned image bundles.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
GO="$ROOT/overlays/backend/go/observability/files"
for overlay in backend/rust next; do
  for file in compose.observability.yaml deploy/observability; do
    diff -ru "$GO/$file" "$ROOT/overlays/$overlay/observability/files/$file"
  done
done
# An overlay reads files from its own directory only, so what the backup variants have
# in common is copied. Edit wal-g's.
for file in deploy/observability deploy/postgres/postgres-exporter-role.sql; do
  diff -ru "$ROOT"/overlays/backend/backup/{wal-g,pgbackrest}/files/"$file"
done

# One image, pinned to one version, everywhere a file or a document names it.
images="$(grep -rhoE 'grafana/otel-lgtm(:[0-9A-Za-z._-]+)?' "$ROOT/overlays" "$ROOT/templates" \
  --include='*.yaml' --include='*.yml' --include='*.md' | sort -u)"
pinned="$(sed -n 's/^ *image: \(grafana\/otel-lgtm:.*\)$/\1/p' "$GO/compose.observability.yaml")"
# Prose may name the image without a tag; a command may not.
if [[ -z "$pinned" || -n "$(grep -v -x -e "$pinned" -e grafana/otel-lgtm <<<"$images" || true)" ]] ||
  grep -rnE 'docker run.*grafana/otel-lgtm( |$)' "$ROOT/overlays" "$ROOT/templates" --include='*.md'; then
  echo "grafana/otel-lgtm must be pinned to one version, found: $images" >&2
  exit 1
fi

# check_rules REGISTRY, with promtool on PATH.
check_rules='
  cd "$1/tests/observability"
  promtool check rules --lint=all --lint-fatal \
    "$1"/overlays/backend/{go/observability,backup/wal-g,backup/pgbackrest}/files/deploy/observability/rules/*.yaml
  promtool test rules ./*.test.yaml'

if [[ -n "${PROMTOOL:-}" ]]; then
  promtool() { "$PROMTOOL" "$@"; }
  PROMTOOL="$(realpath "$PROMTOOL")"
  export PROMTOOL
  export -f promtool
  bash -euc "$check_rules" check_rules "$ROOT"
  echo "Alert rules pass promtool's checks and unit tests."
  echo "Skipped, because PROMTOOL is set: the comparison with the configuration in $pinned."
  exit 0
fi

# promtool ships in the image. The rules are checked while the image's own
# configuration is read.
promtool_log="$(mktemp)"
trap 'rm -f "$promtool_log"' EXIT
docker run --rm -v "$ROOT:/registry:ro" --entrypoint bash "$pinned" \
  -euc "PATH=/otel-lgtm/prometheus:\$PATH$check_rules" check_rules /registry >"$promtool_log" 2>&1 &
promtool=$!

# prometheus.yaml and otelcol.yaml restate what the image defines. This fails when a
# new version of the image changed it.
settings() { sed -e 's/ *#.*//' -e '/^ *$/d' -e '/^---$/d'; }
image="$(docker run --rm --entrypoint cat "$pinned" /otel-lgtm/prometheus.yaml /otel-lgtm/otelcol-config.yaml | settings)"
diff -u --label "$pinned prometheus.yaml" --label "deploy/observability/prometheus.yaml, without its additions" \
  <(sed '/^receivers:$/,$d' <<<"$image") \
  <(settings <"$GO/deploy/observability/prometheus.yaml" | sed -e '/^rule_files:$/,/^  - /d' -e '/^  evaluation_interval:/d')
if ! grep -qxF '      receivers: [otlp, prometheus/collector]' <<<"$image"; then
  echo "The image's metrics receivers changed: update deploy/observability/otelcol.yaml." >&2
  exit 1
fi

if ! wait "$promtool"; then
  cat "$promtool_log" >&2
  exit 1
fi
cat "$promtool_log"
echo "Alert rules pass promtool's checks and unit tests."
