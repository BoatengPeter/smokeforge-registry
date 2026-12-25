# CLAUDE.md — generated Next.js app

Read [AGENTS.md](AGENTS.md), [CONTEXT.md](CONTEXT.md), and [DESIGN.md](DESIGN.md)
first. CONTEXT.md is the source of truth for style and the quality gate;
DESIGN.md owns the visual system.

This is a Next.js App Router application scaffolded by smokeforge.

## Essentials

- **Stack:** Next.js 16.4.6, React 19.3.0, TypeScript 5.9.3, Node 24, Tailwind 4.
- **Package manager:** the `packageManager` field in `package.json` (pnpm default);
  replace `pnpm` in commands with npm or bun if declared.
- **Backend:** standard `src/app/api/**/route.ts` Route Handlers.
- **Validation:** Zod everywhere at trust boundaries.
- **Forms/state:** React Hook Form + Zod with auth; Zustand provider with
  per-request stores when the state overlay is selected.
- **Tests:** Jest + Testing Library; Playwright when the E2E overlay is selected.
- **Agents:** use the project-scoped skills under `.agents/skills` and
  `.claude/skills`; see `skills-lock.json`.

## Non-negotiables

- No secrets in `NEXT_PUBLIC_*`; validate env with Zod.
- Authenticate and authorize inside every protected route handler.
- Do not fetch user-controlled URLs server-side.
- No mutable module-level request state.
- No native controls: use shadcn/ui, and format dates with `@/lib/format/date`.
  `lint` fails otherwise.
- PostHog capture stays opt-in until consent.
- Keep robots rules crawl-safe: do not block `/_next/`, CSS, JS, or images.
- Run `lint`, `typecheck`, `test`, and `build` before claiming completion.

## Changelog, features, and deployment

Read [FEATURES.md](FEATURES.md) before starting. Update it and
[CHANGELOG.md](CHANGELOG.md) in the same change as the code. FEATURES.md lists
finished features only. When the change alters deployment, update
[DEPLOYMENT.md](DEPLOYMENT.md) too.
