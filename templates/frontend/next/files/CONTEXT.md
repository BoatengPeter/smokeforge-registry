# CONTEXT.md — engineering rules for this app

This file is the source of truth for coding style, patterns, and the required
quality gate. Read it before changing code. `AGENTS.md` and `CLAUDE.md` both
reference it. Read `DESIGN.md` before visual work and `PRODUCT.md` for product
truth.

## Agent non-negotiables

These are hard boundaries, not suggestions:

1. **Invoke the relevant frontend skills before acting.** Read the matching
   `SKILL.md` under `.agents/skills` and `.claude/skills` for every area you
   touch. If a task crosses areas, invoke every relevant skill.
2. **Stay inside the selected stack.** Do not introduce another framework,
   router, state manager, ORM, auth system, UI library, or styling system unless
   the user explicitly asks for it.
3. **Use the chosen component library.** This project uses shadcn/ui under
   `src/components/ui`. Prefer its primitives and add missing ones with the
   shadcn CLI. Do not replace them with native controls or another library
   without explicit permission. `pnpm lint` fails on native controls.
4. **Never run a production build until explicitly asked.** Do not run
   `pnpm build`, `npm run build`, `bun run build`, `make build`, or any
   deployment build unless the user requests it. Typechecking, linting, and
   tests are allowed unless the user says otherwise.
5. **Do not deploy, publish, or start long-running services** unless explicitly
   asked.
6. **Do not weaken security defaults** to make a local check pass. Never commit
   secrets, disable auth checks, bypass validation, or make destructive
   database changes without explicit approval.
7. **Keep changes scoped.** Do not modify generated files, dependencies, or
   configuration outside the requested task without explaining why.
8. **Every screen must work at every supported size.** Before calling UI work
   done, verify mobile (360px), tablet (768px), laptop (1024px), and desktop
   (1440px): no horizontal overflow, readable type, usable touch targets, and
   keyboard/focus access. Never ship a hover-only interaction.
9. **Use Impeccable for design work.** Load the `impeccable` skill for visual
   changes, then run the matching workflow for the target:
   - `adapt` when layout or responsive behavior changes.
   - `optimize` when performance, images, or rendering changes.
   - `critique` or `audit` before a design review or technical quality check.
   - `polish` for the final pass before shipping.
   - `document` when the visual system or `DESIGN.md` needs updating.
   Invoke the skill even for a small refinement; do not guess its rules.

## Before any action

Invoke the relevant project skill before starting the work:

| Work area | Required skill(s) |
| --- | --- |
| App Router pages, layouts, route handlers | `nextjs-app-router-patterns` |
| React components, data fetching, performance | `vercel-react-best-practices` |
| Component architecture, modularity, UI quality | `frontend-ui-engineering` |
| Component APIs, composition, providers | `vercel-composition-patterns` |
| Visual direction and layout | `frontend-design` |
| Any visual design, redesign, responsive change, or polish | `impeccable` |
| Describing or naming a motion effect | `animation-vocabulary` |
| Accessibility and interface review | `web-design-guidelines` |
| Tailwind tokens and components | `tailwind-design-system` |
| State management | `zustand` |
| Forms and schemas | `zod` |
| Database schema, queries, migrations | `drizzle` |
| Auth | `better-auth-best-practices`, `better-auth-security-best-practices` |
| GitHub Actions | `github-actions-templates` |
| robots/sitemap/crawlers | `robots-txt` |

If a change crosses areas, invoke every relevant skill. Read the skill's
`SKILL.md`; do not guess its rules.

## Responsive and performance floor

- Mobile-first. Start at 360px and scale up; never design desktop-only.
- Use fluid type and spacing (`clamp()`), wrapping layouts, and min-width media
  queries. No fixed widths that cause horizontal scroll.
- Images must have dimensions or `fill` with a sized parent, meaningful alt text
  when informative, and `sizes` appropriate to the layout.
- Interactive targets must be at least 44×44px on touch screens.
- Respect `prefers-reduced-motion`; motion is enhancement, never required.
- Use loading skeletons for asynchronous content and route-level loading states.
  Match the final layout and dimensions, keep them accessible with `aria-busy` or
  a live status where appropriate, and reserve spinners for short inline actions
  rather than content regions.
- Run `impeccable adapt <target>` for responsive changes and
  `impeccable optimize <target>` for performance-sensitive changes. Do both
  before claiming the UI is complete.

## UI component engineering

Use `frontend-ui-engineering` for every new or substantially changed component.
Add or refresh it with:

```bash
npx skills add https://github.com/addyosmani/agent-skills --skill frontend-ui-engineering
```

Keep each file focused on one responsibility and colocate feature code. Separate
data/container logic from presentation, avoid prop drilling deeper than three
levels, prefer composition over configuration, and do not let a single file own
routing, data fetching, forms, and rendering. No barrel files or generic
`utils/` dumps. Extract a component when a file becomes hard to scan or test.

## UI components: shadcn first

- **Never hand-write shadcn primitives.** Add them with the shadcn CLI:

  ```bash
  pnpm dlx shadcn@latest add <component> --yes
  # npm: npx shadcn@latest add <component> --yes
  # bun: bunx shadcn@latest add <component> --yes
  ```

- **No native interactive controls**, except `<input type="hidden">`. Use
  `Button`, `Input`, `Textarea`, `Label`, `Card`, `Form`, and other
  `@/components/ui/*` primitives instead of raw `<button>`, `<input>`,
  `<textarea>`, `<label>`, `<select>`, dialogs, or checkboxes. `Input` with a
  native type such as `date` or `checkbox` is still a native control.
- For any control, search the shadcn registry first, then add what you find:

  ```bash
  pnpm dlx shadcn@latest search @shadcn -q "<control>"
  pnpm dlx shadcn@latest view @shadcn/<component>
  ```

- Restyle every added component to this project's design system
  ([DESIGN.md](DESIGN.md)): color tokens, radii, and focus rings, in light and in
  dark where the project has a dark theme.
- Compose your own control only where shadcn has nothing, from its primitives, in
  `src/components/ui`.
- **Never install shadcn's `native-select`.** It is a styled `<select>`.
- Semantic layout elements (`main`, `section`, `nav`, `header`, `footer`,
  `form`, headings, lists) remain normal HTML.
- Icons come from `lucide-react` only.
- Style with Tailwind tokens and `class-variance-authority` variants. No inline
  style attributes for layout/color and no hard-coded hex colors in components.
- Prefer composition and explicit variants over boolean prop proliferation.
- When the auth/forms overlay is present, use shadcn `Form` with React Hook
  Form; do not build parallel form wrappers.

### Which component to add

None of these is installed until you need it.

| Need | Use | Add |
| --- | --- | --- |
| A date | DatePicker: `Calendar` in a `Popover` | `pnpm dlx shadcn@latest add calendar popover` |
| A time | `Select` with the times on offer, beside the DatePicker | `pnpm dlx shadcn@latest add select` |
| A choice from a long list | Combobox: `Command` in a `Popover`. The user picks by name and never types an ID | `pnpm dlx shadcn@latest add command popover` |
| A choice from a short list | `Select` | `pnpm dlx shadcn@latest add select` |
| A file | A file field: `Attachment` shows the file, and a visually hidden `Input type="file"` with a `Label` picks it | `pnpm dlx shadcn@latest add attachment input label` |
| Yes or no, or several of a few | `Checkbox` | `pnpm dlx shadcn@latest add checkbox` |
| One of a few, all visible | `RadioGroup` | `pnpm dlx shadcn@latest add radio-group` |
| A setting that applies at once | `Switch` | `pnpm dlx shadcn@latest add switch` |
| One section that opens and closes | `Collapsible` | `pnpm dlx shadcn@latest add collapsible` |
| Several such sections | `Accordion` | `pnpm dlx shadcn@latest add accordion` |
| A sidebar or panel that scrolls | `ScrollArea` with a thin scrollbar | `pnpm dlx shadcn@latest add scroll-area` |

The shadcn `Calendar` formats its own labels. Pass it the locale and time zone from
`@/lib/env`, and show the chosen date with `formatDate`.

### What the linter enforces

`lint/ui-rules.mjs` fails `pnpm lint` on the native controls above, on
`native-select`, and on date formatting outside `src/lib/format/date.ts`. Each
message names the replacement and its command. `src/components/ui` is exempt,
because the primitives wrap native elements. Never disable a rule to pass.
A raw `<label>` breaks the rule too, but the linter does not report it.

Two files of the landing page may use a raw `<button>`, because its design is
finished: `src/components/services-carousel.tsx` and `src/components/site-menu.tsx`.
Do not add a file to that list; use `Button`.

### Tables and scrolling

- A long table lets the page scroll. Keep its header row and first column sticky.
- Never nest a vertical scroll box inside the page.
- Pad the last column, so that no scrollbar covers its content.

## Dates and times

- Format every date with `src/lib/format/date.ts`: `formatDate`, `formatTime`,
  `formatDateTime`, and `formatRelative`. It is the only place that may call
  `Intl.DateTimeFormat` or `toLocale*String`.
- The locale and the time zone belong to the project, not to the visitor:
  `NEXT_PUBLIC_APP_LOCALE` (default `en-US`) and `NEXT_PUBLIC_APP_TIME_ZONE`
  (default `UTC`). So the server and the browser render the same text. They are
  fixed when the app is built, and an invalid value stops the build and `pnpm dev`.
- `formatRelative(value, now)` needs `now`. Take it once on the server and pass it
  down: two clocks give two texts and a hydration error.
- A date without a time (`"2026-03-01"`) keeps its day in every time zone.
- Numbers: `new Intl.NumberFormat(env.NEXT_PUBLIC_APP_LOCALE)`.

## Code layout

`README.md` has the generated file map. Start there before adding a directory:
routes live in `src/app`, server-only code in `src/server`, API helpers in
`src/lib/api`, and TanStack Query hooks/keys in `src/lib/query`. Keep feature
code beside its route or component; do not create generic `utils/` dumps.

## File and import patterns

- Shared types: `src/types/*.ts`.
- Zod schemas: `src/validations/*.ts`; export inferred types with the schema.
- Client stores: `src/lib/stores/`.
- Server-only code: `src/server/`.
- **No barrel files.** Do not create or import `index.ts` re-export files.
  Import the concrete module:

  ```ts
  import { signupSchema } from "@/validations/auth";
  import type { AuthOTPType } from "@/types/auth";
  import { Button } from "@/components/ui/button";
  ```

- Import UI primitives directly (`@/components/ui/button`), never from a barrel.
- Keep client components small; server components are the default.
- Do not pass unnecessary fields across the RSC boundary.
- No mutable module-level request state.

## State and data

- When the Zustand overlay is present, state is state-only: state lives in the
  store, actions live in `AppActions`, and components call actions through
  `useAppActions()`.
- Use the per-request `AppStoreProvider`; never share a store at module scope.
- Read state through selectors from `src/lib/stores/app-selectors.ts`; use
  `useShallow` for multi-field selections.
- Persist only non-sensitive preferences. Never persist auth/session/secrets.
- API rules:
  - Standard `src/app/api/**/route.ts` handlers only as the backend.
  - Validate every boundary with Zod via `parseJson`.
  - Success `{ "data": ... }`; the only error shape is
    `{ "error": { "code", "message", "fields"? } }`.
  - Throw `AppError`; wrap handlers with `withApi`. Never hand-roll error
    responses.
  - Authenticate and authorize inside each protected handler.
  - Never fetch user-controlled URLs server-side (SSRF).
- Logging: use `logger` from `@/server/logger` (Pino). Log unexpected server
  failures; never log secrets, passwords, tokens, or production OTPs.
- Log baseline: JSON lines on stdout with `time`, `level`, `msg`, `service`,
  `env`, `version` (readable lines when `APP_ENV=development`). `src/proxy.ts`
  sets `X-Request-ID`; `withApi` runs the handler inside it, so its lines carry
  `request_id`. Never add `request_id` by hand. Invalid `LOG_LEVEL` or
  `APP_ENV` stops startup (`src/instrumentation.ts`).
- Request line: `withApi(route, handler, options?)` takes the handler's route
  pattern as its folder spells it (`"/api/v1/items/[id]"`) because Next.js
  does not tell a Route Handler which pattern matched;
  `src/app/api/routes.test.ts` fails when it drifts from the folder. It is
  logged in the `{name}` form every stack shares (`/api/v1/items/{id}`;
  catch-alls become `{slug}`). It writes one `http request` line per request with
  `http.request.method`, `http.route`, `http.response.status_code`,
  `duration_ms`, `request_id`, and `client.address`: info below 400, warn for
  4xx, error for 5xx. Pass `{ probe: true }` for health and readiness routes
  so their successful requests are skipped. `LOG_REQUESTS=false` turns the
  line off. Only `withApi` Route Handlers get the line; page renders,
  Server Actions, and static assets do not.
- `client.address` is the connection's peer, recorded by
  `src/server/client-address.ts` from Node's `http.server.request.start`
  channel (Next.js does not expose it). `X-Forwarded-For` counts only when the
  peer is listed in `TRUSTED_PROXIES`. The app hands the peer from that channel
  to its handlers in two **internal request headers**, `x-peer-address` and
  `x-peer-protocol`. Only the app sets them, and it replaces whatever a client
  sent. Never set or forward them in a proxy, and never copy them onto a request
  to the API.
- Unexpected errors end in `toErrorResponse`, which logs them. With the
  `error-tracking` feature it also reports them to Sentry; an `AppError`, a Zod
  error, or a 5xx you answer on purpose is never reported. Never put a secret or
  personal data in an error message.
- Redaction (`src/server/redact.ts`) runs on every line and child logger:
  `Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`, and
  `Proxy-Authorization` keys are dropped; `password`, `token`,
  `access_token`, `refresh_token`, `secret`, `otp`, and `api_key` become
  `[REDACTED]`, in any case and at any depth (`-` matches `_`). It is a
  safety net: never log query strings, headers, or request and response
  bodies.
- An error `withApi` does not recognise is logged as `panic recovered` at
  error level with `panic`, `stack`, and `request_id`; the client gets only
  `{ "error": { "code": "internal_error" } }`.

## Telemetry (OpenTelemetry)

- Instrument with `@opentelemetry/api` only. Only `src/server/observability/`,
  added by the `observability` feature, uses the SDK. Without that feature the
  API records nothing and exports nothing.
- `withApi` opens one server span per request (`src/server/telemetry.ts`),
  joining the trace of an incoming W3C `traceparent`, and records
  `http.server.request.duration` (seconds) and `http.server.active_requests`
  with the attributes the Go and Rust APIs use. Page renders, Server Actions,
  and Route Handlers without `withApi` get only the spans Next.js emits.
- Probes are neither traced nor measured. Pass `{ probe: true }` to `withApi`
  **and** list the route in `src/lib/api/probes.ts`;
  `src/app/api/routes.test.ts` fails when the two differ.
- While a span is active, every log line carries `trace_id` and `span_id`.
  Never add them by hand.
- Metric attributes stay low-cardinality: route patterns and fixed outcomes,
  never raw paths, IDs, or user input. Never record secrets or query strings in
  span attributes: log redaction does not apply to spans.
- Create instruments at module scope of a Route Handler or a module it imports.
  Never create one in a module `src/instrumentation.ts` loads: an instrument
  created before the SDK is installed records nothing.
- `POST /api/v1/echo` is the worked example of a custom span and a business
  metric (`app.echo.calls`). With the feature, `docs/OBSERVABILITY.md` covers
  settings and naming.
- Telemetry is server-side only: never import `@opentelemetry/*` in a client
  component. `traceparent` goes only to the configured API, never to a third
  party.
- `package.json` pins the `@opentelemetry` SDK and exporter packages even though
  the base never imports them, so adding or removing the feature never edits it.
  Keep them, whatever an unused-dependency check says; they are not in the
  build output.

## Security

- Secrets never use `NEXT_PUBLIC_*`; validate server env with Zod.
- `.env` is local only; `.env.example` documents keys.
- Better Auth owns sessions and OTP flows. Keep CSRF, rate limiting, and secure
  cookies enabled.
- PostHog captures only after explicit opt-in; autocapture stays off.

## Quality gate — required after every change

Run these before reporting completion, in this order:

```bash
npx tsc --noEmit     # or: pnpm typecheck
npx eslint .         # or: pnpm lint
pnpm test            # or: npm test / bun run test
pnpm build           # or: npm run build / bun run build
```

For a full gate, run:

```bash
make ci              # install, lint, typecheck, test, build
```

Rules:

- A failing command blocks completion. Report the actual output; never claim
  success without fresh evidence.
- If the E2E overlay is present and UI behavior changed, run `pnpm test:e2e`.
- If Docker or CI files changed, validate the Docker build and the workflow.
- If the change adds commands, update the Makefile and `README.md`.
- Commit the lockfile once it exists; do not commit `.env` or `.smokeforge/`.

## Documentation

- `README.md` — setup, commands, configuration, deployment.
- `docs/ARCHITECTURE.md` — code map, request flow, and change guide.
- `DEPLOYMENT.md` — what to do and check before going live.
- `docs/HOSTING.md` — environment matrix, Docker, Node, Vercel, and rollback.
- `AGENTS.md` — agent mindmap and skill routing.
- `CLAUDE.md` — Claude quick guide.
- `CONTEXT.md` — this file: style, patterns, and the quality gate.

## Environment variables

- All environment access goes through `src/lib/env.ts` or `src/server/env.ts`; both validate with Zod at startup. Log settings (`APP_ENV`, `LOG_LEVEL`, `SERVICE_NAME`, `LOG_REQUESTS`, `TRUSTED_PROXIES`) are the exception: `src/server/log-settings.ts` validates them, because the logger starts before anything else. With the `observability` feature, `src/server/observability/settings.ts` validates the `OTEL_*` settings.
- Never read `process.env` directly in components, hooks, stores, or route handlers.
- Only truly public values use `NEXT_PUBLIC_*`. Secrets and server credentials never use that prefix.
- `.env` stays local; `.env.example` documents keys and safe placeholders. Do not commit `.env` or log values.
- New features add variables through the registry `env` operation and the appropriate validated schema.

## Input validation

- Validate every external input at the boundary: request bodies, query/path parameters, headers, cookies, form values, URL parameters, server responses, and environment values.
- Use Zod schemas for API routes, server actions, forms, and external API responses. Parse before use; never trust `unknown`, `any`, or raw `process.env`.
- Keep client validation for UX and repeat validation on the server. Client checks are never the security boundary.
- Allow-list enums, redirects, origins, sort/filter fields, upload types, and sizes. Never interpolate untrusted values into SQL, shell commands, paths, or HTML.
- Reject invalid input before side effects and return the standard typed error shape.

## Server state

- TanStack Query owns client-side server state. Do not copy fetched server data into Zustand or component-local state.
- Use the typed hooks in `src/lib/query/hooks.ts`; keep query keys in `src/lib/query/keys.ts`.
- Invalidate or update the correct query keys after mutations. Never refetch the world after every write.
- Client hooks are not the security boundary; server route handlers and API endpoints still validate and authorize every request.
