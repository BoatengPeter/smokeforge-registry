# CLAUDE.md

Read [CONTEXT.md](CONTEXT.md) and the code layout in [README.md](README.md). Use
`.agents/skills` or `.claude/skills`; the Rust skills cover best practices,
async patterns, testing, and domain module design. HTTP responses live in
`src/response.rs`; typed errors live in `src/error.rs`. Run `make check` before
reporting completion.

## Changelog, features, and deployment

Read [FEATURES.md](FEATURES.md) before starting. Update it and
[CHANGELOG.md](CHANGELOG.md) in the same change as the code. FEATURES.md lists
finished features only. When the change alters deployment, update
[DEPLOYMENT.md](DEPLOYMENT.md) too.
