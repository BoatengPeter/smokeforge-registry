# AGENTS.md — generated Android app

This project was scaffolded by smokeforge. Read [CONTEXT.md](CONTEXT.md) before
changing architecture and [DESIGN.md](DESIGN.md) before visual work.

## Stack

- Kotlin, Jetpack Compose, Material 3, Navigation Compose
- Hilt + KSP, Retrofit/OkHttp, kotlinx.serialization
- DataStore + Android Keystore token storage
- Gradle Kotlin DSL, version catalog, build-logic conventions

## Layout

```text
app/                  Application, activity, root navigation, session gate
build-logic/          Android application/library/Compose/Hilt conventions
core/common/          Result, errors, dispatcher contracts
core/model/           Pure domain models and repository interfaces
core/designsystem/    Theme, tokens, shared components
core/network/         API interfaces, DTOs, RFC 9457 mapping
core/datastore/       Preferences and encrypted tokens
core/data/            Repository implementations, session policy, Hilt modules
core/testing/         Fakes and test data
feature/auth/         Sign-in, registration, password reset
feature/home/         API status and account
feature/settings/     Appearance, environment, sign-out
```

## Rules

- Features depend on `core:model` and `core:designsystem`; they never depend on
  another feature.
- `core:model` is pure Kotlin. Do not put Android framework types or Hilt
  annotations in domain models.
- ViewModels expose one immutable `UiState` through `StateFlow`; collect with
  lifecycle awareness.
- Repository implementations coordinate network and storage. UI never calls
  Retrofit, DataStore, or Keystore directly.
- Inject `DispatcherProvider`; never hardcode `Dispatchers.IO` in production code.
- Keep tokens in `SessionManager` and encrypted storage. Never log tokens,
  passwords, or authorization headers.
- Use `Navigation Compose`; keep cross-feature navigation in `:app`.
- Use strings resources and accessible labels. Keep touch targets at least 48dp.
- Read and invoke the project-scoped skills before changing this area:
  `.agents/skills/android-clean-architecture/SKILL.md`,
  `.agents/skills/kotlin-patterns/SKILL.md`,
  `.agents/skills/kotlin-testing/SKILL.md`, and
  `.agents/skills/mobile-android-design/SKILL.md`.
- Run `./gradlew test lint assembleDebug` before claiming completion.

## Changelog and features

Two files record what is being built. Update both in the same change as the
code, before reporting completion:

- [FEATURES.md](FEATURES.md): the list of features, with status and where each
  one lives. Read it first to learn what already exists.
- [CHANGELOG.md](CHANGELOG.md): what changed, under `[Unreleased]`.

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
