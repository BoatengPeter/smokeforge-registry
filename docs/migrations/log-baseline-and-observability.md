# Adopt the log baseline and observability in an older project

For a project generated from registry **v0.12.0 or older** that should gain the
log baseline and the `observability` feature. `smokeforge add` cannot do it: a
project is pinned to the registry version it was generated from, and changes to a
base template never reach existing projects. You port the change once, by merge.

This guide uses a Go API and a Next.js web app in one workspace (`apps/api`,
`apps/web`). It works the same for a Rust API or a single app. Desktop and mobile
apps are not covered: they have no log baseline and no observability.

## How it works

Generate your project twice from the templates, once as it was and once as it
would be today. The difference between the two is exactly what the templates
gained, and Git merges it into your code.

```text
old reference ──► new reference     what the templates changed
      │                 │
      └► your project ──┴─► your project + that change
```

| From | You also get |
| --- | --- |
| v0.12.0 | Only the log baseline and observability |
| v0.11.x or older | The v0.12.0 hardening too: request budgets, body limits, rate limits per policy, idempotency handling, and safe migrations. The telemetry counts rate-limit and unknown-field decisions, so port both together, and read the new `docs/API.md` and `DEPLOYMENT.md` for changed answers and settings. |

## 1. Prepare

1. Start from a clean working tree with passing tests.
2. Read `.smokeforge.json` for the registry `tag`, `name`, `variables`, and each
   target's `stack` and `features`. The commands below must repeat them exactly.
3. Pick the new release: the first registry tag after v0.12.0 that has the
   `observability` feature.

## 2. Generate the two references

Generate both outside your project. Use the same name, stacks, features, and
variables; only the tag and the added feature differ. This example is a
hexagonal API with `database:postgres` and `auth:jwt` from the preset:

```bash
REFS="$(mktemp -d)"
reference() {
  smokeforge new "$REFS/$1" --tag "$2" --kind fullstack --preset fullstack-api \
    --backend go/gin-hexagonal --frontend next --name "My Project" \
    --feature totp --feature pagination --feature sync:library \
    --var module_path=example.com/my-project/api --var package_manager=pnpm \
    --no-input --no-git "${@:3}"
}
reference old v0.11.0
reference new <new tag> --feature observability
```

Check the old reference against your project: `git diff --no-index --stat
"$REFS/old" .` should list your own work and nothing you do not recognise. If
whole template files differ, a variable or a feature is wrong.

## 3. Merge the change

Record both references as commits on an unrelated `template` branch, then apply
the second one to your code. `.env` files are ignored by Git and stay out of it.

```bash
PROJECT="$PWD"
git worktree add --detach "$REFS/template"
cd "$REFS/template"
git checkout --orphan template
for version in old new; do
  git rm -rfq .
  cp -r "$REFS/$version/." .
  rm -f .smokeforge.json .smokeforge.lock.json
  git add -A
  git commit -qm "smokeforge template: $version"
done

cd "$PROJECT"
git switch -c adopt-observability
git cherry-pick -n template
```

`git rm` runs inside the temporary worktree only. `git status` now shows the new
files, the merged ones, and the conflicts. Resolve them with these rules:

- **Your behaviour wins, the template's plumbing wins.** Keep your routes,
  handlers, and rules; take the new middleware order, logger, and startup code.
- `CHANGELOG.md`, `FEATURES.md`, `DEPLOYMENT.md`, `AGENTS.md`, `CLAUDE.md`: keep yours,
  and add the template's new entries. An old `docs/DEPLOYMENT.md` is now `DEPLOYMENT.md`
  at the root, and its proxy settings are in `docs/API.md`.
- A file you deleted on purpose stays deleted.

Then refresh the lockfiles and run what the project's CI runs:

```bash
(cd apps/api && go mod tidy && make ci)
(cd apps/web && pnpm install && make ci)
```

When it is merged, clean up: `git worktree remove "$REFS/template"`,
`git branch -D template`, and delete `$REFS`.

## 4. Finish what a merge cannot know

The merge changes template code. Code you wrote yourself still needs these steps.

### Log baseline

| Check in your own code | Go (`apps/api`) | Next.js (`apps/web`) |
| --- | --- | --- |
| Log through the shared logger, with the request's context | Take the logger from the request context | Import `src/server/logger.ts`; no `console.*` on the server |
| Every route gets the request line | Register it on the shared router | Wrap it: `withApi("/api/orders/[id]", handler)`. The pattern comes first and must match the folder; a test checks it. |
| No raw paths, query strings, or bodies in fields | Search your `zap` calls | Search your `logger` calls |
| Secrets and personal data are redacted | `censoredKeys` in `internal/logging/redact.go` | `CENSORED_KEYS` in `src/server/redact.ts` |

**Extend the redaction list** with every personal-data field your app has, in both
apps, and add a test for each. A key matches on its exact last segment in any case
(`patient.national_id` matches `national_id`, not `id`), so list real field names.
In a health app that means names, dates of birth, clinical identifiers, and notes;
in a school app, student and guardian details. Redaction covers log fields only,
never the text of a message, so do not build messages from data.

Things that change for whoever reads the logs:

- Fields have new names: `http.request.method`, `http.route`,
  `http.response.status_code`, `duration_ms`, and `client.address`. Update log
  queries and alerts before you deploy.
- An invalid `LOG_LEVEL` or `APP_ENV` now stops startup. Check the values in every
  environment first.
- Set `TRUSTED_PROXIES` in **both** apps. Until then `client.address` is the
  proxy's address.
- `LOG_REQUESTS=false` turns the request line off if your proxy already logs it.

### Observability

- **Go modules.** The base no longer lists the OTLP exporters and the runtime
  instrumentation: the `observability` overlay adds them to `go.mod`. A new reference
  with the feature has them, so the merge brings them. If you ported an earlier
  release, delete `internal/telemetry/deps.go`, which only kept them in `go.mod`, and
  run `go mod tidy`. In a generated project, `smokeforge remove observability` needs
  smokeforge 0.4.0 or newer.
- **Dependencies.** PostgreSQL, Redis, RabbitMQ, Meilisearch, object storage, and
  Google sign-in are traced by the ported overlay code. A client you added
  yourself needs its own span: `docs/OBSERVABILITY.md` in the API shows how.
- **SQL.** Pass values as parameters. Only the text of a statement with
  placeholders is recorded.
- **Messages.** Trace context travels in RabbitMQ message headers. Deploy the
  worker with the API; a message without the header is still processed, as a trace
  of its own. Each scheduler run is one trace.
- **Web to API.** `traceparent` goes to `API_URL` and `NEXT_PUBLIC_API_URL` only.
  Check that server-side calls use one of them.
- **Personal data.** Redaction does not apply to telemetry. Keep personal data out
  of span attributes, and identifiers of any kind out of metric labels.
- **No `/metrics` endpoint.** Metrics are pushed over OTLP. If your plans ask for a
  scrape endpoint, change them, or record why the app deviates.
- **`otel-lgtm`, alert rules, and dashboards** arrive as `deploy/observability` and
  the `compose*.observability.yaml` files. `apps/web` has its own copy; in a
  fullstack project the root Compose file uses the one in `apps/api`. If you wrote
  your own root `compose.yaml` or `Makefile`, make `docker-up` merge
  `compose.override.*.yaml`, as the new root `Makefile` does.
- **SLOs.** Review the objectives at the top of
  `deploy/observability/rules/slo.yaml`.
- **Export is off until you set `OTEL_EXPORTER_OTLP_ENDPOINT`**, so you can deploy
  the port first and turn telemetry on later. Give the two apps different
  `OTEL_SERVICE_NAME` values, and read the production checklist in
  `docs/OBSERVABILITY.md` before you do.

- **`OTEL_RESOURCE_ATTRIBUTES`.** Values are percent-decoded, a malformed entry is
  skipped with a warning, and only `service.instance.id` can replace an attribute the
  app sets. If you set `service.name` or `deployment.environment.name` there, use
  `OTEL_SERVICE_NAME` and `APP_ENV` instead.

### Two-factor sign-in (`totp`)

Only for a project that has this feature. A login challenge is now good for one
checked code, and the API records used ones in the table `totp_used_challenges`.

- **Run the new migration before the new API starts**: `00007_totp_used_challenges.sql`
  in Go, `0006_totp_used_challenges.sql` in Rust. Without the table every second-factor
  login fails with a 500. If you already have a migration with that number, give the
  new file the next free one; nothing refers to its name.
- **Deploying interrupts sign-ins.** In Rust, challenges and Google sign-ins that were
  started before the deploy are refused, and the user starts again.
- **Secrets are encrypted from now on.** Set `TOTP_ENCRYPTION_KEY` for every process, and
  stop the previous API before you run the migrations: it cannot read the encrypted
  secrets. The steps are in the API's `docs/TOTP.md`.
- **Your own `SecondFactor`** needs the new method: `ConsumeChallenge` in Go,
  `consume_challenge` in Rust.

### Background jobs (`queue:rabbitmq`)

- **Panics.** A handler that panics now fails its job instead of stopping the worker.
- **Rust errors.** Replace `QueueError::Message(error.to_string())` in your handlers
  with `QueueError::caused("what you did", error)`, or a timed-out job is recorded as
  `_OTHER`. A `match` over all variants needs an arm for `Caused`.
- **Rust and Redis.** In `src/main.rs` take the template's `RedisCache::lazy` and
  `SharedLimits::start`. `cache` is no longer an `Option`.

### PostgreSQL backups (`backup:wal-g`, `backup:pgbackrest`)

Only for a project that has `backup:wal-g`, except the last two points. The port brings a metrics exporter to
`deploy/postgres`. What the merge cannot do is change the running database:

- **Set `POSTGRES_EXPORTER_PASSWORD`** in `deploy/postgres/.env`. Compose refuses every
  command until you do.
- **Create the exporter's role.** The file that creates it runs only on an empty volume.
  On your existing database, start the new version with `docker compose up -d --build`,
  which restarts PostgreSQL, then run the commands under "The exporter's database role" in
  `docs/runbooks/postgres-backup-and-restore.md`. Until then `PostgresDown` fires.
- **`POSTGRES_IMAGE` must stay in the family of the image your data was created under.**
  It must be glibc-based (Debian or Ubuntu); WAL-G does not run on Alpine. If you changed
  the base image in the `Dockerfile`, put that image in `.env` instead. Never switch an
  existing cluster between Alpine (musl) and glibc without a dump and restore, or at least
  a `REINDEX` before use: text sorts differently, and its indexes are silently wrong.
- **Route the two new pages.** `PostgresDown` and `PostgresExporterDown` have severity
  `page`, like the SLO alerts.
- **Which variant?** `backup:wal-g` for glibc images (Debian, Ubuntu), and
  `backup:pgbackrest` for Alpine (musl). They have the same Compose file, alerts, and
  runbook, and a project has one of them. Neither reads the other's backups.
- **Your database runs on Alpine and has no backups?** Keep it there: generate the new
  reference with `--feature backup:pgbackrest`. It can take over the existing volume, as
  "Move an existing database here" in its runbook describes. A cluster created under
  glibc or musl stays there unless you dump and restore it.

### Error tracking (Sentry)

Optional, and independent of `observability`: port it now, or later in the same way.
To include it, generate the **new** reference of each app with
`--feature error-tracking:sentry` as well. The diff then also brings the Sentry
client, its dependency, and `docs/ERROR_TRACKING.md`. The hooks it uses are in every
new project, so they arrive with the log baseline either way.

- **Find the other ways out.** Only failures that pass the shared code are reported:
  panics, `response.WriteInternalError` in Go, `AppError::internal` in Rust,
  `toErrorResponse` or an uncaught error in Next.js, and in Go and Rust each failed
  job attempt and scheduled run. Set `SENTRY_DSN` for the worker and the scheduler
  too. Search for handlers that answer
  500 themselves and let them use it.
- **Error messages are sent as they are.** Redaction covers keys, not text. Search for
  messages built from data (`fmt.Errorf` with a name or an email address, for
  example) before you set a DSN, above all in a health or school app.
- **Your redaction list applies.** The personal-data fields you added for the logs are
  redacted in events too.
- **Another Sentry setup.** If the app already has one, remove it first. Two clients
  report everything twice, and `@sentry/nextjs` brings its own instrumentation.
- **It is off until you set `SENTRY_DSN`**, and for the browser
  `NEXT_PUBLIC_SENTRY_DSN` when the web app is built. Use a Sentry project per app.
- **Source maps.** The web app's workflow uploads them once the repository has the
  `SENTRY_AUTH_TOKEN` secret. If you wrote your own workflow, copy that step.

## 5. Prove it

Automate the first four as tests at the API's HTTP boundary.

- [ ] A secret planted in an `Authorization` header and in a nested body key never
      appears in the logs of either app.
- [ ] A valid `X-Request-ID` comes back unchanged and is on every line of the
      request; `bad id!` is replaced by a UUID.
- [ ] `GET /unknown?token=x` logs neither the raw path nor the query.
- [ ] Without `OTEL_EXPORTER_OTLP_ENDPOINT`, each app logs one
      `telemetry export disabled` line and exports nothing.
- [ ] With the local stack (`make docker-up`, then <http://localhost:3001>), one web
      request that reads data is **one trace** across web, API, and database
      (**Explore > Tempo**), and its `trace_id` is in both apps' logs.
- [ ] **Dashboards > App > Golden signals** shows data for both services.
- [ ] With error tracking: a test-only route that panics gives one Sentry event with
      the release, the environment, the `request_id`, and the trace ID, and without
      a secret planted in its headers. Without `SENTRY_DSN`, each app logs one
      `error tracking disabled` line.

## 6. Record the port

The project's `.smokeforge.json` still names the old version and does not list
`observability`. **Leave it alone**: it records what `smokeforge` generated, and
editing it by hand makes later commands act on files they did not write. The
consequences, which your team should know:

- `smokeforge doctor` reports the ported files as drifted. That is correct.
- `smokeforge add` and `smokeforge remove` refuse to run because of the drift. Do
  not use `add --force` for `observability`: its files already exist.
- Port later template changes the same way, with the new reference of this port as
  the old one of the next.

Add this to the project's `CONTEXT.md`, and an entry to each app's `CHANGELOG.md`
and `FEATURES.md`:

```markdown
## Template version

Generated by smokeforge from registry v0.11.0. The log baseline and
`observability` were ported by hand from <new tag> on <date>, following
smokeforge-registry `docs/migrations/log-baseline-and-observability.md`.
`smokeforge doctor` therefore reports drift; that is expected. Do not run
`smokeforge add --force`. Next port: diff from <new tag>.
```
