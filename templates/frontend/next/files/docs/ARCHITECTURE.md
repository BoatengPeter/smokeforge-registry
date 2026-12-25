# Architecture

This app is one Next.js App Router project. Pages render on the server by
default, and Route Handlers under `src/app/api` are its backend. Code is grouped
by where it runs: `src/server` never reaches the browser, `src/components` holds
the UI, and `src/lib` holds what both sides share.

## Code map

| Path | Responsibility |
| --- | --- |
| `src/app/` | Pages, layouts, metadata, `sitemap.ts`, `robots.ts`, and Route Handlers. |
| `src/app/api/` | Route Handlers. Business routes live under `/api/v1`. |
| `src/proxy.ts` | Runs before every request; keeps a valid `X-Request-ID` or creates a UUIDv7. |
| `src/instrumentation.ts` | Runs once at server start: checks the log settings and writes the startup and shutdown lines. |
| `src/components/` | Feature components; `ui/` holds the shadcn/ui primitives, `providers.tsx` the client providers. |
| `src/lib/api/` | `withApi`, `AppError`, the response envelope, Zod parsing, and the typed browser client `apiFetch`. |
| `src/lib/env.ts` | Validated public environment. |
| `src/lib/format/date.ts` | The only date and time formatter, in the project's locale and time zone. |
| `lint/ui-rules.mjs` | ESLint rules: no native controls, and dates only through the formatter. |
| `src/server/` | Logger, redaction, request context, and telemetry. Features add their server code here. |
| `next.config.ts` | Security headers, standalone output, and Turbopack rules. |

Features add their own folders:

| Path | Added by |
| --- | --- |
| `src/lib/query/` | `data:tanstack-query`: query client, keys, and hooks |
| `src/lib/stores/` | `state:zustand`: per-request store and selectors |
| `src/server/db/`, `drizzle/` | `database:postgres`: schema and migrations |
| `src/app/(auth)/`, `src/components/auth/` | `auth:session` or `auth:bff`: sign-in screens |
| `src/server/auth.ts` | `auth:session`: Better Auth, which owns the sessions |
| `src/lib/auth/`, `src/app/api/auth/` | `auth:bff`: the routes that hold the API's tokens in cookies (`docs/AUTH-BFF.md`) |
| `src/server/observability/` | `observability`: OpenTelemetry SDK and export (`docs/OBSERVABILITY.md`) |

## Request flow

```mermaid
flowchart LR
    Browser --> Proxy[src/proxy.ts: X-Request-ID]
    Proxy --> Pages[Server Components]
    Proxy --> Api[withApi Route Handler]
    Pages --> Client[Client Components]
    Client -->|apiFetch| Proxy
    Api --> Validation[Zod parsing]
    Validation --> Server[src/server or an external API]
    Server --> Envelope[data or error envelope]
    Envelope --> Browser
```

`withApi` opens the request span, runs the handler with the request ID in
context, and writes one `http request` line. The `auth` features' routes do not
use it, so they write no request line.

## Error flow

```mermaid
flowchart LR
    Handler -->|throws| Wrapper[withApi]
    Wrapper --> Mapper[toErrorResponse]
    Mapper -->|AppError| Known[its status and code]
    Mapper -->|ZodError| Invalid[422 validation_failed]
    Mapper -->|anything else| Unknown[logged with its stack, 500 internal_error]
```

## Change guide

| Change | Where |
| --- | --- |
| New page | `src/app/<route>/page.tsx`; add public pages to `src/app/sitemap.ts`. |
| New API route | `src/app/api/v1/<name>/route.ts`, exported as `withApi("/api/v1/<name>", handler)`. |
| New health probe | The same, with `{ probe: true }`; list it in `src/lib/api/probes.ts`. |
| New error | Throw `AppError` from `src/lib/api/app-error.ts`. |
| Input validation | A Zod schema in `src/validations/`, parsed with `parseJson`. |
| Browser data fetching | A hook in `src/lib/query/hooks.ts` and its key in `keys.ts`. |
| UI primitive | Add it with the shadcn CLI. Read [DESIGN.md](../DESIGN.md) first. |
| Date on a screen | `formatDate`, `formatTime`, `formatDateTime`, or `formatRelative` from `src/lib/format/date.ts`. |
| Client provider | `src/components/providers.tsx`. |
| Environment setting | `src/lib/env.ts` (public) or `src/server/env.ts` (server only), and `.env.example`. |
| Response header | `next.config.ts`. |

## Boundaries

- Server Components are the default. Add `"use client"` only for state, effects,
  or browser APIs.
- Client components never import from `src/server`. Most of its modules import
  `server-only`, which fails the build.
- Every Route Handler validates its input and authorizes the caller itself.
- Secrets never go into `NEXT_PUBLIC_*` variables or props of client components.
- Request state never lives at module scope.

[CONTEXT.md](../CONTEXT.md) holds the full engineering rules, and
[DEPLOYMENT.md](../DEPLOYMENT.md) covers running the app in production.
