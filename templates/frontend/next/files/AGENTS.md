# AGENTS.md — generated Next.js app

This project was scaffolded by smokeforge. It is a Next.js App Router project.

Read [CONTEXT.md](CONTEXT.md) before changing code. It defines the required
skills, shadcn-first UI rules, file patterns, and the quality gate. Read
[DESIGN.md](DESIGN.md) before visual work and [PRODUCT.md](PRODUCT.md) for
product truth.

## Stack

- Next.js `16.4.6`, React `19.3.0`, TypeScript `5.9.3`
- Node.js 24 LTS
- Package manager: read `packageManager` in `package.json` (pnpm default; npm/bun supported)
- Tailwind CSS 4 with `@tailwindcss/turbopack`, shadcn/ui, Lucide
- Jest + Testing Library; Playwright when the E2E overlay is selected
- Zod; React Hook Form with auth; Zustand with the state overlay
- Pino server logging (the log baseline: JSON lines, request IDs, one request
  line per `withApi` request, redaction; see CONTEXT.md)
- OpenTelemetry API: a server span and HTTP metrics per `withApi` request; the
  `observability` feature adds the SDK and OTLP export
- Optional overlays: Postgres + Drizzle, Better Auth, Zustand, Playwright E2E,
  PostHog, observability, Docker, CI

## Commands

Replace `pnpm` below with the package manager declared in `package.json`.

```bash
pnpm install
pnpm dev
pnpm lint
pnpm typecheck
pnpm test
pnpm test:e2e     # E2E overlay only
pnpm build
pnpm start
```

Database overlays add:

```bash
pnpm db:generate
pnpm db:migrate
pnpm db:studio
```

A lockfile is created by the first install. Commit it and use frozen/CI installs
afterward.

## Architecture

- App Router under `src/app`; Server Components by default.
- The backend is implemented with standard Route Handlers under `src/app/api`:
  - `GET /api/health`
  - `/api/auth/[...all]` when auth is selected
  - versioned business routes under `/api/v1/**`
- Validate request bodies, query strings, and params with Zod.
- Success envelope: `{ "data": ... }`; list responses may add `pagination`.
- Error envelope: `{ "error": { "code", "message", "fields" } }`.
- Never trust client input; authorize inside every protected route handler.
- No server actions as the API layer; use Route Handlers.
- Metadata, OpenGraph image, sitemap, and robots are configured under `src/app`.
- When the auth overlay is present, forms use React Hook Form + Zod.
- When the state overlay is present, read shared client state through the
  per-request Zustand provider; never use module-level mutable request state.

## UI rules

`pnpm lint` enforces these; [CONTEXT.md](CONTEXT.md#ui-components-shadcn-first) has the
details.

- No native interactive controls, except hidden inputs. That includes `Input` with
  `type="date"`, and shadcn's `native-select`, which is never installed.
- For any control, search the shadcn registry first (`pnpm dlx shadcn@latest search`
  and `view`), then add it with `shadcn add`. Compose your own only where shadcn has
  nothing.
- Restyle it to the project's design system: tokens, radii, focus rings, light and
  dark.
- A long table lets the page scroll, with a sticky header and first column. Never nest
  a vertical scroll box inside the page.
- Format dates only with `@/lib/format/date`.

| Need | Add with `pnpm dlx shadcn@latest add` |
| --- | --- |
| Date or time | `calendar popover` (DatePicker), `select` for the time |
| Long list | `command popover` (Combobox); pick by name, never type an ID |
| Short list | `select` |
| File | `attachment input label` |
| Choices | `checkbox`, `radio-group`, `switch` |
| Disclosure | `collapsible`, `accordion` |
| Scrolling panel | `scroll-area` |

## Security

- Never put secrets in `NEXT_PUBLIC_*` variables.
- Validate environment variables with Zod; fail fast on missing required values.
- Do not fetch user-controlled URLs from the server (SSRF).
- Use secure, HTTP-only cookies for sessions.
- Keep `/_next/`, CSS, JS, and images crawlable in robots rules; block `/api/`
  only when appropriate. Pages that need noindex must remain crawlable.
- PostHog is opt-in; do not capture analytics before consent.
- Wrap every Route Handler as `withApi("/api/v1/route/[id]", handler)`: the
  first argument is its route pattern and is recorded as `http.route`. Add a
  probe's route to `src/lib/api/probes.ts`.
- Server errors use `AppError` + `withApi` and Pino; never return ad-hoc error
  shapes or log secrets.
- Docker runs as a non-root user.

## Project-scoped skills

These skills are installed in `.agents/skills` and `.claude/skills`. Read the
relevant `SKILL.md` before changing that area:

- `nextjs-app-router-patterns` — App Router structure, route handlers, data flow
- `better-auth-best-practices` — Better Auth sessions, adapters, and TOTP
- `better-auth-security-best-practices` — auth hardening, cookies, CSRF, secrets, and attack prevention
- `github-actions-templates` — CI workflow patterns, caching, permissions, and Docker publishing
- `frontend-ui-engineering` — component architecture, modularity, and production UI quality
- `drizzle` — schema, queries, migrations, and database access patterns
- `vercel-react-best-practices` — React/Next.js performance rules
- `vercel-composition-patterns` — component composition and state providers
- `animation-vocabulary` — precise names for motion effects (scroll reveal, stagger, spring, easing)
- `impeccable` — design direction, responsive adaptation, critique, audit, and polish
- `frontend-design` — intentional visual direction
- `web-design-guidelines` — interface/accessibility review
- `tailwind-design-system` — Tailwind v4 tokens and components
- `zustand` — state-only stores, actions, providers, selectors
- `zod` — schema and validation patterns
- `robots-txt` — crawl directives, sitemap, AI crawler rules

`skills-lock.json` records sources and hashes. Update it with the skills CLI when
changing skills; do not edit skill copies by hand. Refresh the component
engineering skill with:

```bash
npx skills add https://github.com/addyosmani/agent-skills --skill frontend-ui-engineering
```

Read it before writing components; keep feature files focused, modular, and free
of one-file routing/data/form/presentation mixes.

## Conventions

- Keep client components small; pass only serializable fields across the RSC boundary.
- Avoid barrel imports and client-side waterfalls.
- Use accessible semantic HTML and visible focus states.
- Prefer composition and compound components over boolean prop proliferation.
- Run `lint`, `typecheck`, `test`, and `build` before finishing changes. See
  `CONTEXT.md`; never claim completion without fresh verification output.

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
