# AGENTS.md — generated iOS app

This project was scaffolded by smokeforge. Read [CONTEXT.md](CONTEXT.md) before
changing architecture and [DESIGN.md](DESIGN.md) before visual work.

## Stack

- Swift 6, SwiftUI, Observation, NavigationStack
- Local Swift packages: Core, Networking, Storage, Data, DesignSystem, TestSupport, AuthFeature, HomeFeature, SettingsFeature
- URLSession async/await and Keychain
- XcodeGen 2.48.0
- Swift Testing

## Rules

- Views render state and forward intent; business logic belongs in `@Observable`
  main-actor ViewModels.
- Features never depend on other features. Cross-feature navigation belongs in
  the app target.
- Core, Networking, Storage, and Data must not import SwiftUI or UIKit.
- Inject dependencies through initializers. Do not create live services inside
  views or ViewModels.
- Tokens live in Keychain and never in UserDefaults, logs, or UI state.
- Use immutable value types and typed state models by default.
- Avoid unstructured concurrency. Use `.task` for screen-scoped work and
  structured child tasks for parallel work.
- Use Dynamic Type, VoiceOver labels, and 44pt minimum touch targets.
- Use `@State` only for view-owned state; use `@Bindable` for injected
  observables.
- Keep `project.yml` as the source of truth; do not commit `.xcodeproj`.
- Read and invoke the project-scoped skills before changing relevant code:
  `.agents/skills/write-swift/SKILL.md`,
  `.agents/skills/swiftui-pro/SKILL.md`, and
  `.agents/skills/swiftui-expert-skill/SKILL.md`.
- Run `make ci` on macOS before claiming completion.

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
