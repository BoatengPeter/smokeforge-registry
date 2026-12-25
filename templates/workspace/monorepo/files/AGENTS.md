# AGENTS.md — generated workspace

Read [CONTEXT.md](CONTEXT.md), [CONTEXT-MAP.md](CONTEXT-MAP.md), and the
selected app's `AGENTS.md` before changing code.

This is a composable monorepo. Root guidance covers cross-client boundaries and
workspace orchestration. Platform guidance lives with each app.

## Selected apps

<!-- smokeforge:anchor workspace-agents -->

## Root skills

- `.agents/skills/workspace-orchestration/SKILL.md` — lane routing, commands,
  boundaries, and when to load app-local skills.
- `.agents/skills/api-contract/SKILL.md` — shared auth, error, DTO, and
  environment contract.
- `.agents/skills/cross-client-testing/SKILL.md` — workspace verification and
  failure triage.

Use `.claude/skills/` for the same workspace-level skills when using Claude.

## Rules

- Read the closest app `AGENTS.md` and `CONTEXT.md` before changing that app.
- Keep platform skills under the app that owns them.
- Never put tokens, passwords, or server secrets in root docs, logs, or fixtures.
- Run the narrowest app quality gate first, then workspace `make test`/`make ci`
  when a change crosses client boundaries.
- Keep root docs client-neutral unless a selected-client section explicitly says
  otherwise.
- Do not add a client target outside the generated `apps/` layout.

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
