# CLAUDE.md — smokeforge registry

Read [AGENTS.md](AGENTS.md) and [README.md](README.md) first.

## Purpose

Versioned template registry for smokeforge. M3 has Next.js and the Go/Gin
backend (four architectures) with their project-scoped skills.

## Rules

- Templates are declarative data; never add executable content.
- Keep paths relative and confined to their roots.
- Anchors must match exactly once per supported base.
- Add contract/build tests for every base and overlay×base pair.
- Frontend and Go skills belong inside their template's `.agents/skills` and
  `.claude/skills`, not at the repository root.
- Generated apps must get `AGENTS.md`, `CLAUDE.md`, and `skills-lock.json`.
- CI on the pull request is the gate. Do not build generated projects locally; run
  only `bash -n` and `tests/check-workflows.sh .` before you push.
- Never commit secrets.

## References

- CLI: https://github.com/BoatengPeter/smokeforge
- Stack catalog: https://github.com/BoatengPeter/smokeforge/blob/main/STACKS.md
- Overlay contract: https://github.com/BoatengPeter/smokeforge/blob/main/docs/registry/overlays.md
