# AGENTS.md — generated Go API

This project was scaffolded by smokeforge. It is a DDD Go HTTP API.

Read [CONTEXT.md](CONTEXT.md) before changing code. CONTEXT.md owns the coding
rules, skill routing, and required quality gate.

## Stack

- Go 1.26, Gin, `net/http`
- Spec-first OpenAPI with `oapi-codegen`
- Swagger UI at `/docs`, merged contract at `/openapi.json`
- RFC 9457 error responses
- `caarlos0/env` configuration; `godotenv` for local loading
- Zap structured logging
- `go-playground/validator`
- UUIDv7 identifiers
- GCRA rate limiting per identity or address, in memory or shared through Redis
- Optional PostgreSQL, pgx, sqlc, and goose
- Optional JWT auth with rotating refresh sessions and TOTP
- Optional Docker and GitHub Actions overlays

## Commands

```bash
make install
make run
make dev
make test
make test-race
make test-integration
make lint
make fmt
make fmt-check
make vet
make vulncheck
make generate
make ci
make build
```

Run `make ci` before reporting completion. Read `CONTEXT.md` for the full gate.

## Architecture

```text
cmd/api/                      process startup and graceful shutdown
internal/httpapi/             Gin transport, middleware, OpenAPI, Swagger
internal/response/    Success responses and RFC 9457 error responses
internal/app/                 facade adapting the bounded context to HTTP
internal/ping/domain/         pure ping domain value
internal/ping/application/    ping use case handler
internal/config/              typed environment configuration
internal/logging/             Zap logger construction
internal/telemetry/   OpenTelemetry helpers; SDK setup (observability feature)
internal/errortracking/  unhandled failures; Sentry client (error-tracking feature)
internal/server/              HTTP and pprof lifecycle, graceful shutdown
internal/version/             build metadata
```

Feature overlays use self-contained packages and register through
`httpapi.Registrar`. The base merges each documented registrar's OpenAPI
document into the Swagger UI contract.

## Dependency rules

- `cmd` wires dependencies; it does not contain business logic.
- `httpapi` owns HTTP concerns and may call `app`; `app` may call `service`.
- `service` must not import Gin or `httpapi`.
- Infrastructure packages may depend on service contracts, never the reverse.
- Pass `context.Context` as the first parameter on every request-scoped call.
- Constructors return concrete types; interfaces are defined by consumers.

## API conventions

- OpenAPI is the source of truth. Change the contract before the handler.
- Validate request bodies with `validator` at the transport boundary.
- Success responses match the OpenAPI schema.
- Errors use `application/problem+json` with RFC 9457 fields.
- A valid incoming `X-Request-ID` is kept, anything else becomes a UUIDv7;
  it is echoed in the response and on every log line of the request.
- Logs are JSON lines on stdout (console when `APP_ENV=development`); see
  "Configuration and logging" in [CONTEXT.md](CONTEXT.md).
- Every request gets one `http request` line with the route pattern, never the
  raw path; `LOG_REQUESTS=false` turns it off. Secret-looking keys are
  censored and credential headers dropped at any depth by the logger.
- Never expose internal errors to clients; log them with Zap.
- Instrument with the OpenTelemetry API only; the `observability` feature adds
  the SDK and export. See "Telemetry" in [CONTEXT.md](CONTEXT.md).
- End an unexpected failure with `response.WriteInternalError`: it logs the error
  and reports it when the `error-tracking` feature is present. Never put a secret
  or personal data in an error message.

## Security

- Never commit `.env`, secrets, tokens, or password hashes.
- Use `crypto/rand` for tokens; use Argon2id for passwords when auth is present.
- Use parameterized SQL only; never build queries by concatenation.
- Keep CORS origins explicit; wildcard origins are rejected.
- Keep pprof on the separate opt-in listener.
- Keep refresh cookies Secure, HttpOnly, and SameSite=Lax in production.
- Require explicit CSRF protection for cookie-authenticated refresh/logout.

## Skills to invoke first

Load this one before you start the work, not after it:

- Before adding a route, page, public file, or API endpoint, or deploying to a new
  environment, invoke the `search-indexing-policy` skill (Skill tool; without one, read
  `.agents/skills/search-indexing-policy/SKILL.md`) and check the change against it.
  This app is **private**: every response sends `X-Robots-Tag: noindex, nofollow`.

## Project-scoped skills

Read the matching `SKILL.md` under `.agents/skills` and `.claude/skills` before
changing an area. The full routing table is in `CONTEXT.md`.

Base skills installed:
`golang-code-style`, `golang-testing`, `golang-error-handling`,
`golang-security`, `golang-safety`, `golang-context`, `golang-naming`,
`golang-documentation`, `golang-design-patterns`,
`golang-structs-interfaces`, `golang-performance`, `golang-concurrency`,
`golang-lint`, `golang-benchmark`, `golang-troubleshooting`,
`golang-spf13-viper`, `golang-swagger`, `sql-optimization-patterns`,
`postgresql-optimization`, `search-indexing-policy`, and `robots-txt`.

<!-- smokeforge:anchor feature-skills -->

`skills-lock.json` records sources and hashes. Update it with the skills CLI when
changing installed skills; do not edit skill copies by hand.
The skills CLI rewrites the file in its own format (sorted keys, `./`-prefixed
local sources); smokeforge does not read those fields. When `cache:redis` or
`queue:rabbitmq` recorded the file, `smokeforge doctor` then reports it as
drifted and `smokeforge add` needs `--force`, so add smokeforge features first.

## Changelog, features, and deployment

Three files describe the project. Update them in the same change as the code,
before reporting completion:

- [FEATURES.md](FEATURES.md): the finished features, and where each one lives. Read
  it first to learn what already exists. Add a row only when a feature works and its
  tests pass, and delete the row of a feature you remove. Planned work goes
  elsewhere, such as the project's issues or roadmap.
- [CHANGELOG.md](CHANGELOG.md): what changed, under `[Unreleased]`.
- [DEPLOYMENT.md](DEPLOYMENT.md): what to do and check before going live. Update it
  whenever a change alters deployment: a setting, a secret, a service, a domain, a
  migration step, or anything else for whoever runs the app. Every item has a
  `Check:` line, and secrets are named, never written down.

Skip them only when nothing a user or operator would notice has changed, such
as a refactor or a formatting fix.

## Planning and engineering workflow

Matt Pocock's skills, pinned in `skills-lock.json`, cover how work is planned,
recorded and built:

- `setup-matt-pocock-skills`: run once to configure the issue tracker, triage
  labels and domain docs.
- `wayfinder`: plan work too big for one session as a map of decision tickets.
- `grill-with-docs`, `grilling`, `grill-me`: stress-test a plan.
  `grill-with-docs` and `domain-modeling` record terms in `GLOSSARY.md` and
  decisions as ADRs.
- `to-spec`, `to-tickets`, `triage`: turn a plan into a spec and tracer-bullet
  tickets, and move them through triage.
- `implement`, `tdd`, `code-review`, `codebase-design`, `pr`: build a ticket
  test-first, review it, and write the pull request.
- `prototype`, `research`: answer a design question with a throwaway prototype
  or a cited research note.
- `ask-matt`: which of these fits the situation.

`CONTEXT.md` holds this project's engineering rules, not a domain glossary;
the glossary is `GLOSSARY.md`. If `setup-matt-pocock-skills` offers to rename
it to `GLOSSARY`, decline.
