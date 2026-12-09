#!/usr/bin/env bash
# Workflow contract checks.
#
#   tests/check-workflows.sh              scan every registry workflow template
#   tests/check-workflows.sh <project>... also lint the projects' rendered
#                                          workflows with actionlint
#
# GitHub rejects a whole workflow ("workflow file issue", 0s run) when a
# job-level `if:` calls hashFiles(), which only works in step contexts.
# Root templates know the selected targets and must render only those jobs.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ACTIONLINT="${ACTIONLINT_BIN:-actionlint}"
status=0

# Job keys sit at two spaces under `jobs:`, so job-level keys sit at four.
while IFS= read -r -d '' file; do
  if grep -nE '^    if:.*hashFiles\(' "$file"; then
    echo "error: $file: job-level if: uses hashFiles(); render the job from workspace_* variables or move the check into a step" >&2
    status=1
  fi
done < <(find "$ROOT" -path "$ROOT/.git" -prune -o -path '*/.github/workflows/*' -type f -print0)

if [[ $# -gt 0 ]]; then
  if ! command -v "$ACTIONLINT" >/dev/null 2>&1; then
    echo "actionlint is required to lint rendered workflows (go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12)" >&2
    exit 1
  fi

  for project in "$@"; do
    shopt -s nullglob
    workflows=("$project"/.github/workflows/*.yml "$project"/.github/workflows/*.yaml)
    shopt -u nullglob

    if [[ ${#workflows[@]} -eq 0 ]]; then
      echo "error: $project has no workflows to lint" >&2
      status=1
      continue
    fi

    # shellcheck is not a template dependency; keep actionlint to workflow rules.
    if ! "$ACTIONLINT" -shellcheck= -pyflakes= "${workflows[@]}"; then
      status=1
    fi
  done
fi

if [[ $status -ne 0 ]]; then
  exit "$status"
fi

echo "Workflow checks passed."
