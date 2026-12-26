# Registry verification

CI (`.github/workflows/ci.yml`) is the gate. It runs every script below on each pull
request and each push to `main`, and a newer push cancels the run it replaces. Start
it by hand with `gh workflow run ci.yml --ref <branch>`.

Do not run the builds locally: they need many gigabytes and many minutes. Before you
push, run the light checks: `bash -n` on the scripts you changed and
`tests/check-workflows.sh .`, which lints the registry's own workflows too. Run a
single script locally only to debug a failed job.

`verify-templates.sh` builds generated Go projects from this registry and
validates them, including `golangci-lint run ./...` against each project's own
`.golangci.yml` (requires golangci-lint v2.11.0, the version generated CI pins).

`verify-rust-templates.sh` builds `rust/axum` with the base and `api` presets,
runs rustfmt, clippy, tests, and the release build, and checks database, auth,
Docker, CI, and Rust skill files.

`verify-next.sh` lints, unit-tests, and type-checks a generated Next.js app with
`observability`, `error-tracking:sentry`, and `auth:bff`. The unit tests include the
fixtures that prove each UI lint rule fires. It then lints every other combination of
Next.js features that CI generates, and checks that an invalid `NEXT_PUBLIC_APP_LOCALE`,
`NEXT_PUBLIC_APP_TIME_ZONE`, or `SEARCH_NOINDEX` stops the build. It also builds the Docker
image, which must fail without `NEXT_PUBLIC_APP_URL` and use it when it is given. It runs
that image, and one built with `SEARCH_NOINDEX=true`, through
`contract/search_visibility.py`. When a script starts to generate a new
combination, add it to the list there.

`lint-next.sh PROJECT...` runs ESLint on generated Next.js projects, with one install for
all of them, and fails when the UI rules are missing from a project's config.
`verify-next.sh` and `verify-workspace.sh` use it. It needs `node` and `pnpm`.

`verify-electron.sh` checks the UI rules and the date formatter of the Electron
template. On every standalone and fullstack combination that CI generates, it runs
ESLint, the fixtures that prove each rule fires, and the formatter's tests. It checks
that a valid `VITE_APP_LOCALE` and `VITE_APP_TIME_ZONE` reach the renderer, and that an
invalid one stops the build and the development server. It also checks that `package` stops
without a public `DESKTOP_API_URL` and builds it in. When the `verify-desktop` job
starts to generate a new combination, add it to the list there. That job runs the full
quality gate and the Playwright tests.

`lint-electron.sh PROJECT...` runs ESLint and three test files on generated Electron
projects, with one install for all of them, and fails when a project has no UI rules.
`verify-electron.sh` and `verify-workspace.sh` use it. It needs `node` and `pnpm`.

`verify-desktop-api-url.sh PACKAGE` runs in a generated egui or GPUI project. A release
build with API mode on must stop without `SMOKEFORGE_API_URL`, and the address must be
built in when it is given. The `verify-egui` and `verify-gpui` jobs run it.

`check-ui-rules.sh` fails when the Next.js and Electron copies of `lint/ui-rules.mjs`
differ below the line that ends the project's own paths. `verify-electron.sh` runs it.
It needs no tools, so run it before you push a change to either copy.

`verify-android.sh` generates standalone and fullstack Android projects and runs
their tests, lint, and debug APK builds. It requires `SMOKEFORGE_BIN`, an Android
SDK, JDK 17, and `GRADLE_BIN` or the generated Gradle wrapper.

`verify-ios.sh` generates standalone and fullstack iOS projects, generates the
Xcode project with XcodeGen, runs Swift package tests, and builds for the iOS
Simulator. It requires macOS, Xcode, XcodeGen, and `SMOKEFORGE_BIN`.

`verify-workspace.sh` generates composable workspace projects, including the
all-client shape, API + desktop without web, client-only, and API-only. It checks
root agent files, skills, docs, Make targets, CI jobs, and selected-only app
references. It also covers the `workspace/fullstack` and `workspace/mobile`
roots, asserts that root CI renders exactly the selected targets' jobs, and
runs `check-workflows.sh` on the generated workflows. It lints every web app it
generates with `lint-next.sh` and every Electron app with `lint-electron.sh`, so it
needs `node` and `pnpm` too.

`check-monitoring-files.sh` checks the files of the local observability stack in a
generated project: exactly those of its features, identical across stacks, documented,
and with dashboards that show a service that just started. It builds nothing.
`verify-templates.sh`, `verify-rust-templates.sh`, and `verify-workspace.sh` run it
for every base with `observability`, `backup`, and `docker` in combination.

`check-workflows.sh` rejects job-level `if:` conditions that call
`hashFiles()` in any workflow template (GitHub refuses the whole workflow).
Given project directories, it also runs actionlint on their rendered
workflows; it needs `actionlint` on `PATH` or `ACTIONLINT_BIN`.

`verify-feature-requirements.sh` checks per-stack feature requirements: `ci`
adds `testing:e2e` (and `playwright.config.ts`) on Next.js and Electron, and
leaves Go and egui projects without it. It needs a CLI that understands
`stackRequires` (0.3.11+).

`verify-agent-docs.sh` checks that every stack ships `CHANGELOG.md`, `FEATURES.md`, and
`DEPLOYMENT.md`, that its agent files link all three, and that every overlay adds its
row and its checklist items. That part is static and needs no CLI. With
`SMOKEFORGE_BIN` set it also generates every stack and every kind of workspace, which
together hold every feature on every base, and runs the checkers below on them. A
relative `.md` link that points at no file fails. It then breaks copies of the projects
in eight ways, which the deployment check must notice, and proves that `add` followed
by `remove` leaves `DEPLOYMENT.md` and `FEATURES.md` as they were. It builds nothing.
Without `SMOKEFORGE_BIN` it says that this part was skipped.

`check-doc-links.py PROJECT...` is the checker, and works on any project directory. It
ignores code blocks and the agent skills, which are pinned copies. Each run of
`verify-agent-docs.sh` first proves that the checker fails on a broken link.

`check-deployment-docs.py REGISTRY [PROJECT...]` checks the two files. In `DEPLOYMENT.md`
every item has a `Check:` line, every link, heading, and path exists, and every setting is
one that the app's code reads and its `.env.example` lists, so renaming a setting fails
until the checklist follows. In `FEATURES.md` every row is `done` and says where the
feature lives. A secret of an overlay must have an item, and an overlay without items
must be listed in `NOTHING_TO_DEPLOY`. It needs PyYAML.

`check-skills.py REGISTRY [PROJECT...]` checks `loading-and-empty-states` and
`search-indexing-policy`. Both copies are the pinned version byte for byte,
`skills-lock.json` records them, `robots-txt` ships beside the second, and `AGENTS.md`,
`CLAUDE.md`, and `CONTEXT.md` each have a note that names the skill and says to invoke it.

`check-search-visibility.py public|private PROJECT...` checks that the code, the agent
notes, the checklist, and the documents of a generated Next.js app agree on its search
visibility, and that a private app mentions no sitemap it does not have.
`contract/search_visibility.py URL public|private|staging` checks a running app: headers,
robots meta tag, `robots.txt`, and `sitemap.xml`. `verify-next.sh` runs it on the public
and staging images, and `verify-propagation.sh` on the private web app of a workspace.

`verify-contract.sh` starts a generated Go API and a generated Rust API, runs
the scenarios in `contract/run.py` against both, and fails on any difference a
client could see. Each API runs twice: first with the default request timeout, to
register and sign in, because hashing a password can take seconds on a busy machine,
and then with a two-second one for the scenarios, which must time out before the
three-second lock ends. It needs `DATABASE_SERVER`, a PostgreSQL URL without a
database name, and `psql` (or `PSQL` set to a command that runs it).

It then checks the **log baseline** of the Go API, the Rust API, and a
generated Next.js app (`frontend` preset, built with pnpm and started from
`.next/standalone/server.js`) with `contract/logs.py`. Each target has its own
scenario set: Next.js does not answer the API error-contract scenarios.
`logs.py` starts the app itself, reads its stdout as JSON lines, and checks:

- every line has `time` (RFC 3339, UTC), `level`, `msg`, `service`, `env`, and
  `version`, and `APP_ENV=development` prints console lines instead;
- `LOG_LEVEL=loud` stops startup with an error that names `LOG_LEVEL`;
- exactly one `server started` line (with `address` and `features`) and one
  `server stopped` line after SIGTERM;
- a valid `X-Request-ID` (including 128 characters) is kept, and a 129-character,
  malformed, or missing one is replaced by a UUIDv7, in the response and on
  every line logged during the request;
- one `http request` line per request with `http.request.method`,
  `http.route`, `http.response.status_code`, `duration_ms`, `request_id`, and
  `client.address`;
- `http.route` holds the pattern of a parameterised route in the `{name}` form
  all three stacks share (`/api/v1/library/{id}`), and the raw path appears on
  no line;
- levels follow the status (info, warn for 4xx, error for 5xx); successful
  probes write no request line, and a failing probe is logged at error (Go and
  Rust: `/readyz` while their database refuses connections; Next.js: a probe
  route that answers 503);
- a panicking route logs `panic recovered` at error level with `stack` and the
  request ID, and the client receives the error contract (RFC 9457 for Go and
  Rust, the `{"error": {"code"}}` envelope for Next.js) without the stack;
- `LOG_REQUESTS=false` writes no request line;
- `X-Forwarded-For` sets `client.address` only when the peer is in
  `TRUSTED_PROXIES`;
- a client that sends `X-Peer-Address` and `X-Peer-Protocol`, the headers in which
  the Next.js app hands itself the connection's address, does not choose its
  `client.address`;
- no value of a secret-looking environment variable appears in stdout, nor a
  secret planted in the `Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`,
  and `Proxy-Authorization` headers, the query string, and nested,
  mixed-case body keys.

The script adds test-only routes to its generated copies, never to the
templates: a route that panics in each stack, and for Next.js a cheap route,
a parameterised route, and a failing probe.

It prints a summary that must be identical for all three stacks, and the script
diffs them. Next.js prints its own startup banner, so only its target allows
lines that are not JSON objects. It needs `node` and `pnpm` too.

`verify-telemetry.sh` checks the **observability** contract with a fake
OTLP/HTTP receiver (`contract/otlp.py`), driven by `contract/telemetry.py`. The receiver listens on
127.0.0.1 and decodes OTLP protobuf itself, so the run is hermetic and needs no
protobuf package, database, or collector. CI runs one job per scenario, each with all
its stacks, because the script compares the stacks of one run. It needs
`SMOKEFORGE_BIN` set (`TELEMETRY_STACK` picks the stacks,
default `"go/gin-flat rust/axum next"`; `TELEMETRY_WORKDIR` keeps the generated
projects and summaries for a rerun; `CARGO_TARGET_DIR` reuses a Rust build). It
generates three APIs per stack (two for Next.js), adds test-only routes (a parameterised route, a
JSON-binding route, and a route that answers 500) to the copies, and checks:

- **with `observability`:**
  - with `OTEL_EXPORTER_OTLP_ENDPOINT` empty, and again with
    `OTEL_SDK_DISABLED=true`, nothing reaches the receiver and exactly one
    `telemetry export disabled` info line names the setting;
  - with the endpoint set, one `telemetry export enabled` line, `observability`
    in the startup `features`, and a server span parented from the incoming
    `traceparent`, named `{method} {route}`, with exactly the
    semantic-convention attributes, `http.route` as the pattern (never the raw
    path), and the configured `service.name`;
  - a 5xx sets `error.type` and span status Error, an unknown method becomes
    `_OTHER`, and probes are neither traced nor measured;
  - the request's log lines carry the span's `trace_id` and `span_id`;
  - `http.server.request.duration` arrives as a histogram in seconds with the
    advisory buckets and exactly the semantic-convention attributes, with
    `http.server.active_requests`, the stack's runtime metrics (Go runtime;
    Rust process CPU, memory, and open file descriptors; Node.js event-loop
    delay and utilization), and the
    `app.ping.calls` example;
  - `http.server.unknown_json_fields{outcome="logged"}` and
    `http.server.rate_limit.decisions` (allowed and limited, by `policy`);
  - `OTEL_RESOURCE_ATTRIBUTES` adds percent-decoded attributes and may set
    `service.instance.id`, also to nothing, but replaces no other attribute of the
    app; each malformed entry is one warning with its position, and is skipped;
  - only `/v1/traces` and `/v1/metrics` are used (no OTLP logs), as protobuf;
- **without the feature:** an endpoint and a `traceparent` change nothing: no
  export, no `trace_id` on log lines, no telemetry lines;
- **with `observability` and `cache:redis`, and Redis unreachable:** requests
  still succeed and `http.server.rate_limit.store_errors` counts them by
  `policy`. `REDIS_URL` names a closed port. Go lets the requests through; Rust
  uses in-process limits.

Each mode prints a summary with the name, type, unit, and attribute keys of
every metric the app defines. The script diffs each stack's summaries with those
of the first one; between Go and Rust only the runtime-metric list may differ.

Next.js has these further exceptions, which `comparable` in the script leaves out:

- it has no rate limiter and no `JSON_UNKNOWN_FIELDS`, so those counters and the
  store-errors mode are skipped;
- it answers unknown methods itself, before a Route Handler runs, so `_OTHER` is
  covered by the template's unit tests;
- it wraps each request in spans of its own, so the parent of the contract's
  server span is found by walking up to the incoming `traceparent`, and the
  spans it emits are also checked for query strings.

`verify-telemetry.sh` then checks **Redis recovery** and the **dependency spans** of a
generated Go and a generated Rust project. These scenarios need `docker` and `curl`. Each one starts only the
containers it uses, on random ports of 127.0.0.1, and removes them when it ends:

- **recovery** (Redis; `cache:redis`): the API starts while nothing listens on Redis's
  port, answers, warns once, and counts store errors. Then Redis starts there, and
  without a restart the shared limiter is used and no more errors are counted.
- **data** (PostgreSQL, MinIO; `database:postgres`, `auth:jwt`, `media`): an
  account's `INSERT` is a client span under the request, with placeholders in
  the query text and the planted email and password nowhere in the trace; a
  duplicate one carries its SQLSTATE; `db.client.operation.duration` and the
  `db.client.connection.*` pool metrics arrive; the Google code exchange, which a
  local proxy refuses, is a failed client span without the code; checking and
  deleting an uploaded object are client spans without the object key.
- **jobs** (RabbitMQ, Redis; `queue:rabbitmq`, `cache:redis`,
  `scheduler:leader`): the rate limiter's Redis call is a client span; a
  scheduler run is a root span, its publish a child, and the worker's span a new
  trace that links to the publish and appears on the job's log line.
- **search** (Meilisearch; `search:meilisearch`): a search is a client span
  without the search term.

Each scenario also checks that nothing outside a request makes a client span. Its
summary is keyed by dependency and holds no addresses, and the Rust one must
equal the Go one. The job destination is checked per stack and then left out of
the diff: Go publishes to an exchange, Rust straight to the queue. `TELEMETRY_SCENARIOS` picks from `contract` (everything above
that needs no container), `recovery`, `data`, `jobs`, and `search`; the default is all,
and `TELEMETRY_SCENARIOS=contract` runs without docker.

`verify-propagation.sh` checks **trace propagation in a workspace**. It generates
a web app and a Go API with `observability`, adds two test-only web routes (with
and without `withApi`) that fetch the API and then a third party, and checks with
the same receiver that one request is one trace spanning both services, with and
without an incoming `traceparent`, and that the third party receives no
`traceparent`, `tracestate`, or `baggage`. It also checks that SIGTERM flushes
pending spans and metrics.
`PROPAGATION_WORKDIR` keeps the workspace for a rerun.

`verify-error-tracking.sh` checks **`error-tracking:sentry`** with a fake Sentry
ingest endpoint (`contract/ingest.py`), driven by `contract/error_tracking.py`. It
needs no Sentry account and no network beyond 127.0.0.1. It adds test-only routes (one
that panics after putting its body into the event's context, one that fails
unexpectedly, and one that answers 500 on purpose) to generated copies and checks, per
stack:

- **`remove`:** adding the feature and removing it again restores the project.
  `Cargo.toml` and `package.json` are compared by content, because the CLI writes
  them in its own layout. It needs a CLI newer than v0.3.13;
- **`alone`:**
  - without `SENTRY_DSN` nothing is sent, not even through a proxy, and one
    `error tracking disabled` line says why; an invalid DSN stops the app without
    printing the value;
  - with a DSN, a panic and an unexpected error give one event each, with the
    release, `APP_ENV`, a stack, and the `request_id`, method, and route tags; a 404
    and the deliberate 500 give none;
  - a secret planted in the headers, the query, and the body is in no byte sent, nor
    is the client's address; secret keys in the context are censored;
  - there is no trace ID, only events are sent (no transactions or sessions), and a
    panic right before SIGTERM still arrives;
- **`traces`:** the same with `observability` on. Events and log lines carry the trace
  ID of the incoming `traceparent`, and Sentry's own requests are not traced;
- **`jobs`** (Go and Rust; needs `docker` for a throwaway RabbitMQ): the heartbeat job
  of the generated copy fails with an error, and with a panic when it is retried.
  There is one event per `job failed` line, with the job's type, attempt, and trace ID
  and without its payload. Then RabbitMQ stops, and each failed scheduled run is one
  event. Without `SENTRY_DSN` the same jobs send nothing.

The summaries of the stacks are diffed. `ERROR_TRACKING_STACK` picks the stacks
(default `"go/gin-flat rust/axum next"`), `ERROR_TRACKING_STEPS` the steps, and
`ERROR_TRACKING_WORKDIR` keeps the projects for a rerun. CI runs `jobs` in a job of its
own.

`verify-alert-rules.sh` checks the **monitoring files** without generating a
project or needing `SMOKEFORGE_BIN`: `promtool` accepts every rule file, the unit
tests in `observability/*.test.yaml` pass (burn rates that must and must not fire,
saturation, backups), the Go, Rust, and Next.js overlays hold identical copies, as do
the two backup variants, `grafana/otel-lgtm` is pinned to one version everywhere, and
the image's own configuration is still what `prometheus.yaml` and `otelcol.yaml` restate. It uses
the `promtool` in the `grafana/otel-lgtm` image. Where that image does not fit on the
disk, `PROMTOOL=/path/to/promtool` runs a local one, from the Prometheus release the image
bundles, without docker; the comparison with the image's configuration is then skipped. The Go overlay's copies are the
ones to edit; copy them to the other two.

`verify-local-stack.sh` is the **real-collector** run, and the live demo. For each
stack in turn it generates a project with `observability` and `docker`, checks its
merged Compose file (and a fullstack project's), starts the `otel-lgtm` service
from it, runs the app as a process, and queries through Grafana
(`contract/local_stack.py`):

- a request's trace is in Tempo under the incoming trace ID, which is also on the
  request's log line;
- `http.server.request.duration` is in Prometheus with the route pattern, and the
  SLO rules derive error ratios from it;
- every rule file is loaded and healthy, every dashboard is provisioned, every
  dashboard query is valid, and the panels the stack must fill have data;
- for Go with `backup:wal-g`, and for Rust with `backup:pgbackrest`: the exporter is
  scraped through the drop-in target, and `PostgresWALArchiveFailing` fires for a database that cannot archive.

`LOCAL_STACK` picks the stacks (default `"go/gin-flat rust/axum next"`),
`LOCAL_STACK_WORKDIR` keeps the generated projects for a rerun, and
`LOCAL_STACK_KEEP=1` leaves Grafana running on port 13001 (`GRAFANA_PORT`) to look
at. The image needs about 4 GB of free disk. In CI it is the
`verify-local-stack` job, one runner per stack.

`verify-postgres-backup.sh` drills one backup variant, which `BACKUP_VARIANT` picks:
`wal-g` (default) or `pgbackrest`. First, without docker, it adds the feature to a
project of every Go and Rust base and removes it again, which must restore every file
(`BACKUP_STEPS=generate` stops there). Then it archives to MinIO, checks the archiver metrics that the
backup alerts read, drops a table, and restores to just before the drop by
executing the `drill` blocks of the generated runbook. It also checks that:

- `POSTGRES_IMAGE` in `.env` reaches the build, and a base of the wrong C library
  (Alpine for wal-g, Debian for pgbackrest) stops it with a message that names the
  requirement;
- the exporter gets no superuser credentials, its role has `pg_monitor` and nothing
  else, and rotating its password as the runbook says works;
- `pg_up` is 1 after the restore, and 0 while the database is stopped;
- for `pgbackrest`: the repository is encrypted, the first backup is full and the next
  differential, archiving creates the repository without a failed attempt, and changing the
  key as the runbook says starts a new one on the running database.

The generated project's files are mounted into containers. Docker Desktop mounts only the
folders it shares, which may not include `/tmp`: set `TMPDIR` to a folder in your home
directory there.

`verify-templates.sh` also runs the Go database, library, and TOTP replay tests when `TEST_DATABASE_URL`
is set. The Rust tests use `TEST_DATABASE_URL` and `TEST_REDIS_URL` the same way.

All other scripts require `SMOKEFORGE_BIN` pointing to a built smokeforge binary.
The Rust script also requires `cargo` and a Rust toolchain.

```bash
SMOKEFORGE_BIN=../smokeforge/bin/smokeforge ./tests/verify-rust-templates.sh
```

## Live desktop sync E2E

The generated desktop suite includes an opt-in sync test. Set
`SYNC_E2E_API_URL`, `SYNC_E2E_EMAIL`, and `SYNC_E2E_PASSWORD` after starting a
migrated and seeded Go/Rust API. Without those variables the test is skipped.

The test signs into the desktop, creates a Library item, and polls the API
snapshot until the item is present.
