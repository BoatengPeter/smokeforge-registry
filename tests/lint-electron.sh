#!/usr/bin/env bash
# Runs ESLint, the lint fixtures, and the date formatter's and API address's tests on generated
# Electron projects: the UI rules of the template (lint/ui-rules.mjs) must pass with
# every combination of features.
#   tests/lint-electron.sh <project>...
# Everything these need is in the base package.json, so the first project's
# dependencies are installed once and the others borrow them. Install scripts are
# skipped: nothing here starts Electron or loads a native module.
# Needs node and pnpm.
set -euo pipefail

if [[ $# -eq 0 ]]; then
  echo "usage: $0 <generated Electron project>..." >&2
  exit 1
fi

installed="$(cd "$1" && pwd)"
if [[ ! -d "$installed/node_modules" ]]; then
  (cd "$installed" && pnpm install --prefer-offline --no-frozen-lockfile --ignore-scripts)
fi

tests=(tests/unit/ui-rules.test.ts tests/unit/format-date.test.ts tests/unit/api-url.test.ts)
failed=0
fail() {
  echo "$1" >&2
  failed=1
}
for project in "$@"; do
  if [[ ! -e "$project/node_modules" ]]; then
    ln -s "$installed/node_modules" "$project/node_modules"
  fi
  # A project without the rules or the tests would pass, so check for both.
  if ! (cd "$project" && node_modules/.bin/eslint --print-config src/renderer/src/main.tsx) | grep -q 'shadcn@latest add select'; then
    fail "$project: the UI rules are not in the ESLint config"
  fi
  if (cd "$project" && node_modules/.bin/eslint .); then
    echo "ok  lint $project"
  else
    fail "$project: ESLint failed"
  fi
  for test in "${tests[@]}"; do
    [[ -f "$project/$test" ]] || fail "$project: $test is missing"
  done
  if (cd "$project" && node_modules/.bin/vitest run "${tests[@]}"); then
    echo "ok  tests $project"
  else
    fail "$project: the UI tests failed"
  fi
done
exit "$failed"
