# CLAUDE.md — generated mobile + API workspace

Read [AGENTS.md](AGENTS.md), [CONTEXT.md](CONTEXT.md), and
[CONTEXT-MAP.md](CONTEXT-MAP.md) before changing code.

## Rules

- Read the selected app's own `AGENTS.md`, `CONTEXT.md`, and skills first.
- Keep app-specific code, docs, and skills inside the app.
- Keep root guidance limited to cross-app behavior and workspace commands.
- Run `make ci` when changing more than one app.
- Never persist or log tokens, passwords, or server secrets.

## Skills

Matt Pocock's planning and engineering skills live under `.claude/skills/`
(`wayfinder`, `grill-with-docs`, `to-spec`, `to-tickets`, `triage`,
`implement` and the rest): see "Planning and engineering workflow" in
`AGENTS.md`. Platform skills live in each app.

## Changelog, features, and deployment

Read [FEATURES.md](FEATURES.md) before starting. Update it and
[CHANGELOG.md](CHANGELOG.md) in the same change as the code. FEATURES.md lists
finished features only. When the change alters deployment, update
[DEPLOYMENT.md](DEPLOYMENT.md) too.
