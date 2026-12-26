# CLAUDE.md

Read [CONTEXT.md](CONTEXT.md) and [README.md](README.md). Use the project-scoped
skills under `.agents/skills` or `.claude/skills`; `electron-best-practices` is
mandatory for Electron changes. Keep the renderer sandboxed, validate every IPC
payload, and run `make lint typecheck test build` before reporting completion.
In the renderer, use shadcn/ui instead of native controls, and format dates with
`@/lib/format/date`; `make lint` fails otherwise.

## Skills to invoke first

Load this one before you start the work, not after it:

- Before building or reviewing any screen that fetches data (a list, table, dashboard,
  record, or search), invoke the `loading-and-empty-states` skill (Skill tool; without
  one, read `.agents/skills/loading-and-empty-states/SKILL.md`) and apply it: render all
  six states.

## Changelog, features, and deployment

Read [FEATURES.md](FEATURES.md) before starting. Update it and
[CHANGELOG.md](CHANGELOG.md) in the same change as the code. FEATURES.md lists
finished features only. When the change alters deployment, update
[DEPLOYMENT.md](DEPLOYMENT.md) too.
