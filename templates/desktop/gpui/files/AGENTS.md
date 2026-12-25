# AGENTS.md — GPUI desktop app

Read `CONTEXT.md`, `DESIGN.md`, and `CLAUDE.md` before changing code.

## Required skills

Read and follow the installed project skills:

- `.agents/skills/gpui-kit/SKILL.md` — GPUI Kit setup, components, entities, async, focus, testing, coding guides.
- `.agents/skills/gpui-kit-design-guides/SKILL.md` — design and accessibility guides.
- `rust-async-patterns`, `rust-patterns`, `rust-testing`, `rust-best-practices-apollo`, `rust-best-practices-beautifulrust`.

Do not invent GPUI APIs. Search the pinned source or GPUI Kit documentation.

## Design system (do not deviate)

Read `DESIGN.md` (theme and rules) and `docs/STATES.md` (error, empty,
degraded, confirmation states) before any visual change.

- Colours, font, base size, and radii come only from
  `crates/ui/themes/smokeforge.json`, installed by `crates/ui/src/theme.rs`.
  Application code reads `cx.theme()`; no hex, `rgb`, or `hsla` anywhere else.
- Size with rem helpers (`p_4()`, `gap_3()`, `text_sm()`, `w_60()`), not `px(...)`.
- Shared presentation lives in `crates/ui/src/components/`. Pages compose GPUI
  Kit components and these wrappers; they do not restyle components locally.
- Every failure, empty, degraded, or destructive situation uses a pattern from
  `docs/STATES.md`. Never show an empty state when a read failed.
- One primary button per area. Tags stay neutral unless the state has meaning.
- When you add a theme key, component, page, or state, update `DESIGN.md`,
  `docs/UI.md`, or `docs/STATES.md` in the same change, and add a test.
- Check every visual change in light and dark.

## Rules

- Keep GPUI out of `core`, `api-client`, and `storage`.
- Put reusable theme/components in `crates/ui`.
- Keep models and views separate; views render and emit actions.
- No blocking work in render or foreground spawn.
- Store subscriptions and tasks.
- Use semantic theme tokens, never raw colors.
- Commit `Cargo.lock`; never upgrade GPUI casually.

## Component sourcing and creation

Use this order before writing UI:

1. **Check GPUI Kit first.** Search the installed `gpui-kit` skill, `https://gpui-kit.com/llms.txt`, and the specific component page at `https://gpui-kit.com/component/<name>.md`. Prefer the existing `Sidebar`, `TitleBar`, `StatusBar`, `Button`, `Input`, `Select`, `Dialog`, `Command`, `DataTable`, `VirtualList`, `Resizable`, and other shipped components.
2. **Check the pinned source.** If the docs are ambiguous, inspect the `gpui-kit` source in `~/.cargo/registry/src` for the exact pinned version. Do not invent an API from memory.
3. **Wrap in `crates/ui`.** If the product needs a repeated visual or behavior, add a thin project wrapper/component there using `cx.theme()` tokens and GPUI Kit behavior. Feature views must not fork component behavior.
4. **Create only when missing.** If GPUI Kit has no suitable component, create it in `crates/ui` following the Design Guides. It must have a small builder-style public API, semantic theme tokens, stable `ElementId`s, keyboard/focus behavior, and tests.
5. **Never paste arbitrary third-party code into a feature view.** Check the license, pin it, and keep shared primitives in `crates/ui`.

Component state belongs in an `Entity<T>` owned by the view or model. Do not keep state in `render`.

## Non-negotiable skills

Before writing or changing any GPUI code or UI, you **MUST** invoke and read both project skills:

1. `.agents/skills/gpui-kit/SKILL.md`
2. `.agents/skills/gpui-kit-design-guides/SKILL.md`

Do not start implementation until both are loaded and their Coding Guides and Design Guides have been read. If context is lost, reload both. Also invoke the matching Rust skills when changing async, patterns, tests, or review-sensitive code.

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
