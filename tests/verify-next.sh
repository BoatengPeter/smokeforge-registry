#!/usr/bin/env bash
# Lints, tests, and type-checks a generated Next.js app with the features that add
# unit tests of their own: observability, error tracking, and the auth BFF. Then it
# lints every other combination of Next.js features that CI generates, and checks
# that an invalid locale, time zone, or search flag stops the build, and that the Docker image needs
# the public address and tells search engines what it should. The production build is
# covered by verify-contract.sh and verify-telemetry.sh.
# Needs node, pnpm, docker, and SMOKEFORGE_BIN.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI_BIN="${SMOKEFORGE_BIN:?SMOKEFORGE_BIN must point to an executable smokeforge binary}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# generate NAME PRESET [FEATURE...]
generate() {
  local name="$1" preset="$2" features=()
  shift 2
  for feature in "$@"; do features+=(--feature "$feature"); done
  "$CLI_BIN" new "$TMP/$name" --registry "$ROOT" --kind frontend --stack next --name "Verify Next" \
    --preset "$preset" "${features[@]}" --var package_manager=pnpm --no-input --no-git >"$TMP/$name.log" 2>&1 || {
    cat "$TMP/$name.log" >&2
    return 1
  }
}

echo "== lint, tests, and types: observability, error tracking, auth BFF"
generate next frontend observability error-tracking:sentry auth:bff
test -f "$TMP/next/src/server/observability/resource-attributes.test.ts"
cd "$TMP/next"
pnpm install --no-frozen-lockfile
pnpm lint
pnpm test
pnpm typecheck

echo "== lint: every other combination of features that CI generates"
# A new combination in another script belongs here too. The scripts that build a
# Next.js app do not lint it, because they add test-only routes to it.
generate base frontend
generate observability frontend observability
generate sentry frontend error-tracking:sentry
generate sentry-observability frontend error-tracking:sentry observability
generate docker-observability frontend docker observability
generate ci frontend ci:github
generate bff frontend auth:bff docker ci:github
generate bff-observability frontend auth:bff docker ci:github observability
generate bff-zustand frontend auth:bff state:zustand docker ci:github
generate session fullstack
generate session-ci fullstack docker ci:github
generate session-all fullstack observability docker ci:github analytics:posthog error-tracking:sentry
"$ROOT/tests/lint-next.sh" "$TMP/next" "$TMP"/{base,observability,sentry,sentry-observability,docker-observability} \
  "$TMP"/{ci,bff,bff-observability,bff-zustand,session,session-ci,session-all}

echo "== an invalid locale, time zone, or search flag stops the build"
for setting in NEXT_PUBLIC_APP_LOCALE=en_US NEXT_PUBLIC_APP_TIME_ZONE=Africa/Atlantis SEARCH_NOINDEX=yes; do
  if env "$setting" pnpm build >"$TMP/build.log" 2>&1; then
    echo "The build accepted $setting" >&2
    exit 1
  fi
  if ! grep -q "Invalid environment" "$TMP/build.log" || ! grep -q "${setting%%=*}" "$TMP/build.log"; then
    echo "The build failed on $setting without naming it:" >&2
    cat "$TMP/build.log" >&2
    exit 1
  fi
  echo "ok  $setting"
done

echo "== the Docker image needs the public address"
image="smokeforge-verify-next-$$"
trap 'docker rm -f "$image" >/dev/null 2>&1 || true; docker rmi -f "$image" >/dev/null 2>&1 || true; rm -rf "$TMP"' EXIT
cd "$TMP/docker-observability"
if docker build --progress=plain -t "$image" . >"$TMP/image.log" 2>&1 || ! grep -q "NEXT_PUBLIC_APP_URL is not set" "$TMP/image.log"; then
  cat "$TMP/image.log" >&2
  echo "The image was built without NEXT_PUBLIC_APP_URL, or the error did not name it" >&2
  exit 1
fi
echo "ok  no address, no image"
docker build --progress=plain --build-arg NEXT_PUBLIC_APP_URL=https://www.example.org -t "$image" . >"$TMP/image.log" 2>&1 || {
  cat "$TMP/image.log" >&2
  exit 1
}
docker run -d --name "$image" -p 127.0.0.1:3100:3000 "$image" >/dev/null
for _ in $(seq 30); do
  if curl -fsS http://127.0.0.1:3100/sitemap.xml >"$TMP/sitemap.xml" 2>/dev/null; then break; fi
  sleep 1
done
if ! grep -q 'https://www.example.org' "$TMP/sitemap.xml" || grep -q localhost "$TMP/sitemap.xml"; then
  docker logs "$image" >&2
  cat "$TMP/sitemap.xml" >&2
  echo "The sitemap of the image does not use the public address" >&2
  exit 1
fi
echo "ok  the image uses the address it was built with"
python3 "$ROOT/tests/contract/search_visibility.py" http://127.0.0.1:3100 public
docker rm -f "$image" >/dev/null

echo "== a staging image asks search engines not to list it"
docker build --progress=plain --build-arg NEXT_PUBLIC_APP_URL=https://staging.example.org \
  --build-arg SEARCH_NOINDEX=true -t "$image" . >"$TMP/image.log" 2>&1 || {
  cat "$TMP/image.log" >&2
  exit 1
}
docker run -d --name "$image" -p 127.0.0.1:3100:3000 "$image" >/dev/null
for _ in $(seq 30); do
  if curl -fsS http://127.0.0.1:3100/api/health >/dev/null 2>&1; then break; fi
  sleep 1
done
python3 "$ROOT/tests/contract/search_visibility.py" http://127.0.0.1:3100 staging

# Compose passes the address from .env to the build as well as to the server.
if [[ "$(docker compose config | grep -c 'NEXT_PUBLIC_APP_URL: http://localhost:3000')" -lt 2 ]]; then
  docker compose config >&2
  echo "Compose does not pass NEXT_PUBLIC_APP_URL to the build" >&2
  exit 1
fi

echo "All Next.js template checks passed."
