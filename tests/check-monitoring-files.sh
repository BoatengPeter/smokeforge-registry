#!/usr/bin/env bash
# File checks for the local observability stack of generated projects. Builds and
# starts nothing; verify-local-stack.sh checks that the stack works.
#
#   tests/check-monitoring-files.sh PROJECT [FEATURE...]
#
# PROJECT is an app generated with observability, backup, or both. The features it
# has: observability, backup:wal-g or backup:pgbackrest, docker. The files of the
# others must be absent.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROJECT="$1"
shift
SHARED="$ROOT/overlays/backend/go/observability/files"

fail() {
  echo "  $PROJECT: $*" >&2
  exit 1
}
has() { [[ " $features " == *" $1 "* ]]; }
features="$*"
variant="$(grep -oE 'backup:[a-z-]+' <<<"$features" | cut -d: -f2 || true)"
BACKUP="$ROOT/overlays/backend/backup/$variant/files"

# Exactly the files of the selected features, unchanged.
expected="$(
  if has observability; then (cd "$SHARED" && find deploy/observability -type f); fi
  if [[ -n "$variant" ]]; then (cd "$BACKUP" && find deploy/observability -type f); fi
)"
actual="$(cd "$PROJECT" && if [[ -d deploy/observability ]]; then find deploy/observability -type f; fi)"
diff <(sort <<<"$expected") <(sort <<<"$actual") >&2 || fail "deploy/observability has the wrong files (< missing, > unexpected)"
while IFS= read -r file; do
  source="$SHARED/$file"
  [[ -f "$source" ]] || source="$BACKUP/$file"
  cmp -s "$source" "$PROJECT/$file" || fail "$file differs from ${source#"$ROOT"/}"
done <<<"$expected"

if has observability; then
  cmp -s "$SHARED/compose.observability.yaml" "$PROJECT/compose.observability.yaml" || fail "compose.observability.yaml differs from the Go overlay's"
  [[ -f "$PROJECT/compose.override.observability.yaml" ]] || fail "compose.override.observability.yaml is missing"
  image="$(awk '$1 == "image:" {print $2}' "$PROJECT/compose.observability.yaml")"
  grep -Eq '^docker run .*'"${image//./\\.}"'$' "$PROJECT/docs/OBSERVABILITY.md" || fail "docs/OBSERVABILITY.md has no docker run line for $image"
  for heading in '### The local stack' '### SLO alerts' '## Production checklist'; do
    [[ "$(grep -cxF "$heading" "$PROJECT/docs/OBSERVABILITY.md")" == 1 ]] || fail "docs/OBSERVABILITY.md must have one \"$heading\""
  done
elif compgen -G "$PROJECT/compose*.observability.yaml" >/dev/null; then
  fail "has the local stack without the observability feature"
fi
if [[ -n "$variant" ]]; then
  grep -q '^  postgres-exporter:' "$PROJECT/deploy/postgres/compose.db.yml" || fail "compose.db.yml has no postgres-exporter"
  [[ "$(grep -cxF '### PostgreSQL backups' "$PROJECT/docs/OBSERVABILITY.md")" == 1 ]] || fail "docs/OBSERVABILITY.md must have one \"### PostgreSQL backups\""
fi
if has docker && has observability; then
  grep -q 'wildcard compose.override.\*.yaml' "$PROJECT/Makefile" || fail "make docker-up does not merge the compose overrides"
fi

python3 - "$PROJECT/deploy/observability/dashboards" <<'PY'
import json
import pathlib
import sys

problems = []
for path in sorted(pathlib.Path(sys.argv[1]).glob("*.json")):
    for panel in json.loads(path.read_text())["panels"]:
        if panel["type"] != "timeseries":
            continue
        defaults = panel["fieldConfig"]["defaults"]
        name = f"{path.name}: {panel['title']}"
        # A service that just started has one point per series; "never" hides it.
        if defaults["custom"]["showPoints"] != "auto":
            problems.append(f"{name}: showPoints must be auto")
        if defaults["unit"] == "percentunit" and (defaults.get("min"), defaults.get("max")) != (0, 1):
            problems.append(f"{name}: a share needs an axis from 0 to 1")
        # Apps export every 60 s. Without this, a data source set to a shorter
        # interval gives rate() a window with one sample, and the panel is empty.
        rates = any("$__rate_interval" in target["expr"] for target in panel["targets"])
        if rates and path.name == "golden-signals.json" and panel.get("interval") != "1m":
            problems.append(f"{name}: interval must be 1m")
if problems:
    sys.exit("  " + "\n  ".join(problems))
PY
