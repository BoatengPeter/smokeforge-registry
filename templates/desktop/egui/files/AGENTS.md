# AGENTS.md — egui desktop app

Read `CONTEXT.md` before changing code. Before any visual work read
`DESIGN.md` (tokens and rules), `docs/UI.md` (shell, components, recipes), and
`docs/STATES.md` (error, empty, offline, and confirmation states).

## Architecture

- `crates/core` — domain and validation; no egui or I/O frameworks.
- `crates/api-client` — generated OpenAPI client and HTTP adapters.
- `crates/storage` — SQLite, migrations, settings, keyring-facing persistence.
- `crates/app` — egui state, actions, views, theme, i18n.
- `crates/desktop` — eframe entry point and platform bootstrap.

## Design system (do not deviate)

- Colours, type, spacing, radii, and shadows come only from
  `crates/app/src/theme.rs`. No `Color32::from_rgb` or magic sizes elsewhere.
- Icons come only from `crates/app/src/icons.rs`. Add a variant there; never
  embed icon images for UI chrome.
- Widgets used in more than one place live in `crates/app/src/components/`.
  Pages in `crates/app/src/views/` compose them; they do not custom-paint.
- Every failure, empty, degraded, or destructive situation uses a pattern from
  `docs/STATES.md`. Never show an empty state when a read failed.
- One primary button per area. Badges are neutral unless the state has meaning.
- When you add a token, icon, component, page, or state, update `DESIGN.md`,
  `docs/UI.md`, or `docs/STATES.md` in the same change, and add a test.
- Check every visual change in light, dark, and high contrast.

## Rules

- Do not put business logic inside a widget closure.
- Do not block the UI thread.
- Pin exact egui/eframe versions and read the changelog before upgrades.
- Use the theme tokens; no raw component colors.
- Keep the renderer/API boundary in `main`/`api-client`; no tokens in UI state.
- Use `egui_kittest` accessibility checks for interactive widgets.
- Read and follow `.agents/skills/egui-component-engineering/SKILL.md` before component work.
- Read the matching Rust skill before changing that area:
  - `rust-async-patterns` — Tokio, channels, workers, cancellation, and background tasks.
  - `rust-patterns` — ownership, errors, module boundaries, and API design.
  - `rust-testing` — test layout, fixtures, async tests, and failure cases.
  - `rust-best-practices-apollo` — practical Rust review and correctness.
  - `rust-best-practices-beautifulrust` — idiomatic, maintainable Rust.
- `skills-lock.json` records the vendored Rust skill sources and hashes.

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
