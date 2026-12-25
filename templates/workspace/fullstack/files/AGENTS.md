# AGENTS.md — generated fullstack workspace

Read [CONTEXT.md](CONTEXT.md), [CONTEXT-MAP.md](CONTEXT-MAP.md), and the
`AGENTS.md` of the app you are changing before changing code.

This workspace holds an API and a web app, and optionally desktop or mobile clients. Root guidance covers cross-app wiring, environment,
and workspace commands. Platform guidance and platform skills live with each app
under `apps/`.

## Apps

[CONTEXT-MAP.md](CONTEXT-MAP.md) lists the apps this workspace was generated with
and what each one owns. Each app has its own `AGENTS.md`, `CONTEXT.md`, and
skills under `.agents/skills` and `.claude/skills`.

## Rules

- Read the closest app `AGENTS.md` and `CONTEXT.md` before changing that app.
- The API is the authority for authentication, authorization, and persistence.
- Keep app-specific code, docs, and skills inside the app that owns them.
- Never put tokens, passwords, or server secrets in root docs, logs, or fixtures.
- Run the narrowest app quality gate first, then `make ci` when a change crosses
  app boundaries.
- When an API contract changes, update every client that uses it in the same
  change, and update [CONTEXT-MAP.md](CONTEXT-MAP.md) if a boundary moves.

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

These root files cover the product as a whole. Each app under `apps/` keeps its
own FEATURES.md and CHANGELOG.md; record app-level detail there. The checklist in
DEPLOYMENT.md exists once, here.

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

`CONTEXT.md` and `CONTEXT-MAP.md` hold this project's engineering rules, not a domain glossary;
the glossary is `GLOSSARY.md`. If `setup-matt-pocock-skills` offers to rename
them to `GLOSSARY`, decline.
