# smokeforge-registry

Versioned template registry for [smokeforge](https://github.com/BoatengPeter/smokeforge).

**Status:** Next.js, the four Go/Gin architectures, the Rust/Axum backend, the
full Electron app shell, the native egui desktop base, the Android Compose and
iOS SwiftUI production bases, optional fullstack mobile/desktop composition, and the composable `workspace` root are implemented. The desktop shell includes React Router, shadcn/ui, Drizzle SQLite,
Library CRUD, utility-process Activity, Settings/Diagnostics, auto-update
wiring, OAuth PKCE, offline Library sync with idempotency/retries/manual
conflicts, and an optional tray. Go includes PostgreSQL,
users/JWT auth, Google OAuth, TOTP, Redis
cache, RabbitMQ queues, scheduler leadership, dedupe, gzip, image media,
Meilisearch search, RabbitMQ index sync, signed pagination, Docker, CI, Swagger
UI, embedded migrations, and project-scoped Go skills. Rust includes Axum,
SQLx/Postgres, JWT auth with email verification/reset and Google OAuth, Redis
cache, signed pagination, TOTP enrollment/login/recovery, Meilisearch search
with RabbitMQ sync, private S3/MinIO/R2 media with imgproxy transforms, RabbitMQ
worker retries/scheduler, Redis dedupe and leader election, gzip queue
compression, a Go-parity response/error layer, Docker, CI, and five Rust skills.
Contract/build-matrix automation is the remaining M3 work.

## Layout

```text
manifest.yaml
templates/
  backend/go/
    gin-flat/ gin-layered/ gin-hexagonal/ gin-ddd/
  backend/rust/
    axum/
  frontend/next/
  mobile/android/compose/             # Android Compose production base + Kotlin skills
  mobile/ios/swiftui/                 # iOS SwiftUI base + Swift/XcodeGen skills
  workspace/mobile/                   # API + mobile workspace root
  workspace/monorepo/                 # composable API/web/desktop/mobile root
  desktop/electron/                   # secure TypeScript Electron base
  desktop/egui/                       # native Rust egui base + component/Rust skills
  workspace/fullstack/                # root CONTEXT-MAP, Makefile, env docs
overlays/
  backend/go/                          # database, auth, cache, queue, media, search, pagination
  backend/rust/                        # database, auth, cache, queue, scheduler, dedupe, media, search, sync, pagination
  next/                                # database, auth, bff, state, data, testing, posthog, observability, error-tracking, docker, ci
  workspace/fullstack/mobile/           # web + mobile workspace wiring
  workspace/mobile/                    # API + mobile workspace wiring and root CI
  desktop/electron/                    # data, state, storage:sqlite, testing, CI
  desktop/egui/                         # egui base CI overlay
  workspace/fullstack/                 # root compose, local observability stack, and CI aggregation
  workspace/monorepo/                  # composable root skills, docs, Make, CI
tests/                                 # contract/build matrix
```

## Current Go decisions

- Four explicit Gin stacks: flat, layered, hexagonal, and DDD.
- Shared scaffold contract: `cmd/api`, `internal/httpapi`, configuration and
  main anchors, plus self-contained feature packages.
- Auth uses a transport-neutral application core with HTTP, PostgreSQL, email,
  and Google OAuth adapters under `internal/auth/*`.
- Spec-first OpenAPI with `oapi-codegen`; Swagger UI at `/docs`.
- Gin, Zap, `caarlos0/env`, validator, RFC 9457, rate limiting, graceful
  shutdown.
- Go and Rust share one HTTP contract: error codes, time and size budgets, rate
  limits, and idempotency. `tests/verify-contract.sh` compares running servers.
- Go, Rust, and Next.js share one log baseline: JSON lines on stdout with the
  same field names, validated `X-Request-ID`s on every request log line, one
  `http request` line per request with the route pattern (`LOG_REQUESTS`),
  deep redaction, panics logged with their stack, and startup and shutdown
  lines. `tests/verify-contract.sh` checks it from stdout.
- Every Go base, the Rust base, and Next.js instrument against the OpenTelemetry API (a server span per
  request, `http.server.request.duration`, in-flight requests, rate-limit and
  unknown-field counters, `trace_id` on log lines), which records nothing until
  the variant-less `observability` feature installs the SDK and OTLP/HTTP
  export. Each code overlay appends its feature name to the startup line's
  `features`. `tests/verify-telemetry.sh` checks the stacks with a fake OTLP
  receiver and diffs what they emit. Next.js has no rate-limit or unknown-field
  counters.
- The Go and Rust overlays that call a dependency (PostgreSQL, Redis, RabbitMQ and its
  scheduler, Meilisearch, object storage, Google sign-in) trace it themselves,
  through the OpenTelemetry API, and add a section to the generated
  `docs/OBSERVABILITY.md` at the `observability-dependencies` anchor.
- With `observability`, each app also ships `deploy/observability` and a pinned
  `grafana/otel-lgtm` Compose service, for development only: SLO burn-rate and
  saturation alert rules, a golden-signals dashboard, and drop-in folders for
  rules, dashboards, and scrape targets. The `backup` variants contribute to the same
  folders. The files are identical in the Go, Rust, and Next.js overlays.
- `backup` has two variants with the same operator surface, one per C library:
  `backup:wal-g` for glibc PostgreSQL images (Debian, Ubuntu) and `backup:pgbackrest`
  for Alpine ones. A database created under one library stays there unless it is dumped
  and restored. An overlay reads files from its own directory only, so the exporter's
  role, the alert rules, the dashboard, and the scrape target are identical copies, which
  `tests/verify-alert-rules.sh` compares. `tests/verify-postgres-backup.sh` drills a
  restore with each.
- In a workspace, server-side fetches from the web app send `traceparent` to the
  configured API and to no other origin, so one trace spans web and API.
  `tests/verify-propagation.sh` checks it. The browser is not traced.
- In Go the `observability` overlay adds the OTLP exporters and the runtime
  instrumentation to `go.mod`, so `smokeforge remove observability` needs smokeforge
  0.4.0 or newer there. `otel/sdk` and `otel/sdk/metric` stay in the Go bases, because
  the bases' own tests record spans and metrics with them. The Rust and Next.js bases pin their SDK crates and packages,
  unused until the overlay's code needs them, and the overlay edits no manifest.
- `error-tracking:sentry` for Go, Rust, and Next.js is independent of
  `observability`: one Sentry event per panic, per unexpected error, and per
  failed job attempt or scheduled run (Go and Rust), nothing
  without `SENTRY_DSN`, the log baseline's redaction on every event, and the
  OpenTelemetry trace ID when there is one. The bases hold only the hooks; the
  overlay adds the SDK, so removing it needs a smokeforge newer than v0.3.13.
  `tests/verify-error-tracking.sh` checks the stacks with a fake ingest endpoint
  and diffs what they report. Next.js source maps are uploaded by the `ci:github`
  workflow, and only when `SENTRY_AUTH_TOKEN` is set.
- Every stack ships `CHANGELOG.md`, `FEATURES.md`, and `DEPLOYMENT.md`, which agents keep
  current. `FEATURES.md` lists finished features only; planned work lives elsewhere.
- `DEPLOYMENT.md` ("Before you go live") is a checklist at the project root, and each item
  has a `Check:` line. A workspace has one, with a section per app; the file in each app
  only points there. The three workspace templates hold identical copies, and their base
  items repeat those of the app templates, because a template cannot include another.
- Each overlay adds a row to `FEATURES.md` (`insertRow` at the anchor `features`) and its
  items to `DEPLOYMENT.md` (`insertBefore` with `scope: project`, at `deployment-api`,
  `deployment-web`, `deployment-desktop`, or `deployment-project`; a warning that nobody may
  miss goes to `deployment-callouts`). Paths start with `{{.target_prefix}}`. This needs
  smokeforge 0.5.0. `smokeforge remove` takes both out again in a project with one app.
  `tests/check-deployment-docs.py` compares the settings they name with the code that reads
  them.
- Presets: `api` (default backend: Postgres + JWT) and `api-custom` (choose features).
- Frontend presets: `fullstack` (default) and `frontend`.
- Mobile presets: `mobile` (client-only) and `mobile-api` (API + Postgres/JWT).
- Workspace preset: `workspace-api` (optional API foundation with CI).
- Android base: Compose, Material 3, Hilt/KSP, Retrofit, encrypted DataStore,
  email/password auth, debug/staging/release variants, CI.
- iOS base: SwiftUI, local Swift packages, XcodeGen, Keychain, Swift Testing,
  debug/staging/release xcconfigs, macOS CI.
- Desktop presets: `desktop` (Electron + React + TypeScript, TanStack Query,
  Zustand, SQLite) and `desktop-egui` (native Rust, rusqlite/refinery, keyring,
  egui_tiles, full CI). Electron package manager is selectable (pnpm, npm, or
  bun).
- Desktop dev loops: Electron `make dev` is `electron-vite dev --watch`
  (React Fast Refresh with a dev-only CSP from `src/shared/csp.ts`, preload
  reload, main restart; `make dev-inspect` adds the V8 inspector). egui and
  GPUI `make dev` use pinned cargo-watch to rebuild and restart on save
  (`make dev-tools`, `make watch-check`, `make watch-test`). Each base ships
  `docs/DEVELOPMENT.md`.
- Fullstack mobile: opt in with repeatable `--mobile android/compose` and/or
  `--mobile ios/swiftui`; adds `apps/android` and/or `apps/ios`. Web is generated
  only with explicit `--frontend next`. API + mobile without web uses
  `workspace/mobile`.
- Fullstack desktop: opt in with `--desktop electron` and explicit `--frontend next`; adds the same desktop
  base with main-process auth, SQLite, and the offline Library sync outbox. The
  egui stack is available as a standalone base and will gain the same API/sync
  composition in its milestone issues.
- Fullstack presets: `fullstack-api` (web + API) and `mobile-api` (API + mobile, no web).
- Composable workspace: opt in with `--kind workspace`, an optional `--backend`,
  optional `--frontend next`, one `--desktop electron|egui|gpui`, and repeatable
  `--mobile` clients. It uses `workspace/monorepo`; root skills and agent docs
  route to app-local skills and contexts.
- Rust: `rust/axum` single-crate layered base with SQLx/Postgres, JWT auth,
  Redis cache, signed pagination, TOTP login/recovery, RabbitMQ retries/search
  sync, Redis dedupe/leader election, MinIO/imgproxy media, Meilisearch, Docker,
  CI, and five project-scoped Rust skills.
- Overlays: Postgres/pgx/sqlc/goose, optional Redis cache, RabbitMQ worker and
  scheduler, Redis scheduler leadership, dedupe, gzip, users/JWT auth, Google
  OAuth, email verification/reset, TOTP login/recovery, MinIO/imgproxy/nginx or
  Cloudflare R2 media, Meilisearch search, RabbitMQ search index sync, signed
  cursor/offset pagination, Docker, CI, embedded migrations, and optional
  demo-user seeding.
- All 17 Go skills plus `sql-optimization-patterns` and `postgresql-optimization` ship in the base; `cache:redis` adds `redis-patterns` and `queue:rabbitmq` adds `rabbitmq-development`.

## Current Next decisions

- One composable `next` base; `fullstack` is the default frontend preset.
- Presets: `fullstack` (Next-owned auth) and `frontend`. The `fullstack-api`
  kind preset combines Next.js with a Go/Rust API.
- Add Docker, CI, E2E, and PostHog with `--feature`. `auth:bff` is auto-added
  for `fullstack-api` when the API uses `auth:jwt`.
- Next 16.4.6, React 19.3.0, TypeScript 5.9.3, Node 24.
- pnpm default; npm and bun selectable.
- App Router; `route.ts` Route Handlers are the backend.
- Tailwind 4, Jest, Zod, Pino.
- Metadata API, OpenGraph image, sitemap, robots.
- `search_visibility` decides what search engines may list. `public` is a website with a
  sitemap; its staging builds set `SEARCH_NOINDEX=true`. `private` sends noindex
  everywhere and has no sitemap. The default `auto` is public for a project on its own
  and private in a workspace (from `target_prefix`), because one template has one default.
  The workspace roots declare the variable too, with `private` as its default. A template
  cannot leave a file out, so the path of `sitemap.ts` renders to a test in a private app.
- The Go and Rust APIs always send `X-Robots-Tag: noindex, nofollow`.
- Overlays: Postgres/Drizzle, Better Auth/RHF, Zustand, TanStack Query,
  API JWT BFF, Playwright E2E, PostHog, Docker, CI. `ci` requires `testing:e2e` on Next.js and
  Electron (manifest `stackRequires`), so CI always runs Playwright there.
- Required overlays are auto-added; removal is guarded unless `--cascade`.

Full stack and version details: [STACKS.md](https://github.com/BoatengPeter/smokeforge/blob/main/STACKS.md).

## Skills policy

Generated apps receive their own agent skills under `.agents/skills` and
`.claude/skills`, plus `AGENTS.md`, `CLAUDE.md`, and `skills-lock.json`.
Composable workspace roots receive only cross-cutting workspace skills, root
agent routers, and a root lockfile; platform skills stay in each app. Next, Go,
Rust, Android/Kotlin, Swift/SwiftUI, and the egui component skills are scoped to
the generated app, not to the smokeforge CLI repo.

Every template (each app template and the `monorepo`, `fullstack` and `mobile`
workspace roots) ships Matt Pocock's planning and engineering skills (`wayfinder`,
`grill-with-docs`, `to-spec`, `to-tickets`, `triage`, `implement` and the rest),
copied from one pinned commit of
[mattpocock/skills](https://github.com/mattpocock/skills) and recorded in each
`skills-lock.json`.

`loading-and-empty-states` (Next.js, Electron, and the `monorepo` and `fullstack` roots)
and `search-indexing-policy` (Next.js, Go, Rust, and every root, with `robots-txt` beside
it) have no upstream repository: `skills-lock.json` records them as `local`, with a hash.
Each has a note in `AGENTS.md`, `CLAUDE.md`, and `CONTEXT.md` that says when to invoke it.
`tests/check-skills.py` checks the copies, the hashes, and the notes.

## Release format

Registry releases publish:

```text
registry.tar.gz      # archive with a top-level registry/ directory
registry.sha256      # sha256sum output
```

smokeforge fetches `<source>/download/<tag>/registry.tar.gz` and verifies the
checksum before extraction.

## Development

The registry is declarative: no hooks or executable template content. Every
overlay operation must be validated and covered by contract tests once the
manifest is introduced. Shell commands are only allowed in maintainer scripts
outside template content.

## Documentation

- [Adopt the log baseline and observability in an older project](docs/migrations/log-baseline-and-observability.md)
- [Agent guide](AGENTS.md)
- [Claude guide](CLAUDE.md)
- [smokeforge architecture](https://github.com/BoatengPeter/smokeforge/blob/main/docs/architecture.md)
- [Overlay model](https://github.com/BoatengPeter/smokeforge/blob/main/docs/registry/overlays.md)
