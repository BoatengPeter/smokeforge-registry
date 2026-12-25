#!/usr/bin/env bash
# Runs ESLint on generated Next.js projects: the UI rules of the template
# (lint/ui-rules.mjs) must pass with every combination of features.
#   tests/lint-next.sh <project>...
# Everything the lint config needs is in the base package.json, so the first
# project's dependencies are installed once and the others borrow them.
# Needs node and pnpm.
set -euo pipefail

if [[ $# -eq 0 ]]; then
  echo "usage: $0 <generated Next.js project>..." >&2
  exit 1
fi

installed="$(cd "$1" && pwd)"
if [[ ! -d "$installed/node_modules" ]]; then
  (cd "$installed" && pnpm install --prefer-offline --no-frozen-lockfile)
fi

failed=0
for project in "$@"; do
  if [[ ! -e "$project/node_modules" ]]; then
    ln -s "$installed/node_modules" "$project/node_modules"
  fi
  # A project without the rules would pass, so check that they are active.
  if ! (cd "$project" && node_modules/.bin/eslint --print-config src/app/page.tsx) | grep -q 'shadcn@latest add select'; then
    echo "$project: the UI rules are not in the ESLint config" >&2
    failed=1
  elif (cd "$project" && node_modules/.bin/eslint .); then
    echo "ok  lint $project"
  else
    echo "$project: ESLint failed" >&2
    failed=1
  fi
done
exit "$failed"
