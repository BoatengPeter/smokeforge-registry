# AGENTS.md — generated Rust API

This project was scaffolded by smokeforge. It is a single-crate Axum API with
domain-oriented modules. Read [CONTEXT.md](CONTEXT.md) before changing code.

## Commands

```bash
make install
make run
make test
make fmt-check
make clippy
make check
make build
```

## Layout

```text
src/main.rs        process startup and graceful shutdown
src/lib.rs         crate composition, router, OpenAPI
src/config.rs      figment + dotenv configuration
src/telemetry.rs   log baseline: JSON lines on stdout (see CONTEXT.md)
src/telemetry/     spans of calls to dependencies (OpenTelemetry API)
src/request_id.rs  X-Request-ID validation
src/request_telemetry.rs  the request span and HTTP metrics (OpenTelemetry API)
src/metrics.rs     every metric instrument, created once
src/request_log.rs one "http request" line per request (LOG_REQUESTS)
src/error.rs       application error type and status mapping
src/response.rs    success helpers and RFC 9457 problem responses
src/json.rs        ValidJson extractor: use it instead of axum::Json for input
src/budget.rs      time and size budgets per route class
src/ratelimit/     GCRA limiter, client address, and stores
src/state.rs       cheaply cloneable AppState and readiness
src/health/        liveness and readiness routes
src/db/            sqlx pool and database adapters (overlay)
src/auth/          JWT auth service and routes (overlay)
src/observability/ OpenTelemetry SDK and OTLP export (observability feature)
src/error_tracking.rs  hands over panics and internal errors; the
                   error-tracking feature adds the Sentry client
docs/              API contract and architecture map
tests/             integration tests and shared helpers
```

Do not create `handlers/`, `services/`, or `models/` kind directories. Organize
new modules by use case. Keep handlers thin; put application logic in services
and infrastructure behind traits where a consumer needs substitution.

Instrument with `tracing` spans and the OpenTelemetry API only; the
`observability` feature adds the SDK and export. See "Telemetry" in
[CONTEXT.md](CONTEXT.md).

End an unexpected failure with `AppError::internal`: it is reported when the
`error-tracking` feature is present. Say what failed, and never put a secret or
personal data in the text.

## Skills to invoke first

Load this one before you start the work, not after it:

- Before adding a route, page, public file, or API endpoint, or deploying to a new
  environment, invoke the `search-indexing-policy` skill (Skill tool; without one, read
  `.agents/skills/search-indexing-policy/SKILL.md`) and check the change against it.
  This app is **private**: every response sends `X-Robots-Tag: noindex, nofollow`.

## Project-scoped skills

Read the matching `SKILL.md` under `.agents/skills` and `.claude/skills` before
changing code:

- `rust-best-practices-apollo` — Apollo's idiomatic Rust guidance.
- `rust-best-practices-beautifulrust` — comprehensive Rust style, API, and
  design guidance.
- `rust-async-patterns` — Tokio, async traits, cancellation, and concurrency.
- `rust-testing` — unit, integration, async, property, and coverage patterns.
- `rust-patterns` — ownership, errors, traits, and domain module structure.
- `search-indexing-policy` — what search engines may list, and how to make that true.
- `robots-txt` — robots.txt syntax and AI crawler rules.

`skills-lock.json` records sources and content hashes.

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
