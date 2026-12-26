# CLAUDE.md

Read [CONTEXT.md](CONTEXT.md) and the code layout in [README.md](README.md). Use
`.agents/skills` or `.claude/skills`; the Rust skills cover best practices,
async patterns, testing, and domain module design. HTTP responses live in
`src/response.rs`; typed errors live in `src/error.rs`. Run `make check` before
reporting completion.

## Skills to invoke first

Load this one before you start the work, not after it:

- Before adding a route, page, public file, or API endpoint, or deploying to a new
  environment, invoke the `search-indexing-policy` skill (Skill tool; without one, read
  `.agents/skills/search-indexing-policy/SKILL.md`) and check the change against it.
  This app is **private**: every response sends `X-Robots-Tag: noindex, nofollow`.

## Changelog, features, and deployment

Read [FEATURES.md](FEATURES.md) before starting. Update it and
[CHANGELOG.md](CHANGELOG.md) in the same change as the code. FEATURES.md lists
finished features only. When the change alters deployment, update
[DEPLOYMENT.md](DEPLOYMENT.md) too.
