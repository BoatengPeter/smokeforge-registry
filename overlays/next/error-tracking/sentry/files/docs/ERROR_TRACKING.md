# Error tracking

The app sends the errors nobody handled to [Sentry](https://sentry.io), so you see
them grouped, counted, and with their stack. The server and the browser have a
switch each. Both are off until you set a DSN, and work with or without the
`observability` feature.

## Turn it on

1. Create a Next.js project in Sentry and copy its DSN.
2. For server errors, set `SENTRY_DSN` where the server runs.
3. For browser errors, set `NEXT_PUBLIC_SENTRY_DSN` where the app is **built**; it can
   be the same DSN. Everyone who opens the app can read it.
4. Raise `version` in `package.json` with each release. Sentry shows it as the release.

Leave both empty on your machine and in tests. The server logs one line at startup:
`error tracking enabled`, or `error tracking disabled` with the reason. A
`SENTRY_DSN` that is not a DSN stops the startup with an error that names the setting
and does not print the value.

| Setting | Read | Meaning |
| --- | --- | --- |
| `SENTRY_DSN` | at startup | Where server events go. Empty sends nothing. |
| `NEXT_PUBLIC_SENTRY_DSN` | at build | Where browser events go. Empty sends nothing, and the browser never downloads the Sentry client. |
| `APP_ENV` | both | The environment of every event. For the browser, the value at build counts. |

## What is reported

| What happens | Event |
| --- | --- |
| A `withApi` Route Handler throws something unexpected | One, with the error and its causes |
| A page, a Server Action, or another Route Handler throws | One |
| The server process has an uncaught exception or unhandled rejection | One |
| The browser has an uncaught error or unhandled rejection | One |
| An `AppError`, a Zod error, or a 5xx you answer on purpose | None |
| The client left before a `withApi` handler failed | None |

An error that your own `error.tsx` shows is handled, so it is not reported. Report it
there if you want it:

```tsx
"use client";
import { captureException } from "@sentry/browser";
import { useEffect } from "react";

export default function ErrorPage({ error }: { error: Error }) {
  useEffect(() => {
    captureException(error);
  }, [error]);

  return <p>Something went wrong.</p>;
}
```

## What an event holds

- The release and the environment, and from the server the host name.
- From the server, the tags `request_id`, `http.request.method`, and `http.route` (the
  pattern, such as `/api/items/{id}`). Search the logs for the same `request_id`.
- From the server with `observability` on, the trace ID of the request. Search your
  traces for it. Without it there is no trace ID. Sentry's own tracing stays off:
  OpenTelemetry does that job.
- From the browser, the page's address without its query string and fragment.

Events never hold the client's address, headers, cookies, query strings, or bodies,
and the browser records no clicks, sessions, or replays. Everything with keys
(contexts, extras, tags, and breadcrumbs) goes through the same redaction as the logs:
credential headers are dropped, and values of keys such as `password` and `token`
become `[REDACTED]`.

**Error messages are sent as they are.** Never put a secret or personal data in one.

## Add your own context

A request in `withApi` has its own Sentry scope, so what you add stays with it:

```ts
import * as Sentry from "@sentry/node";

Sentry.setTag("plan", "free");
```

Pages and Server Actions share one scope. Pass the context with the error instead:
`Sentry.captureException(error, { tags: { plan: "free" } })`.

## Readable stacks

The build shrinks the code, so Sentry needs the source maps to show your own file
names and lines. With the `ci:github` feature, the workflow uploads them on every push
to `main`, once the repository has:

| Name | Kind | Value |
| --- | --- | --- |
| `SENTRY_AUTH_TOKEN` | secret | A Sentry organization token |
| `SENTRY_ORG` | variable | The organization's slug |
| `SENTRY_PROJECT` | variable | The project's slug |

Without the secret the step says so and does nothing. The step is in the workflow of
every project with `ci:github`, and is skipped while this file does not exist, so it
starts to work when you add this feature later. With another CI, run the same
two commands:

```bash
SENTRY_SOURCE_MAPS=true make build
npx --yes @sentry/cli@4.9.0 sourcemaps upload .next
```

**Never deploy that build.** It serves the source maps to everyone. The normal build
removes them as soon as it has compiled.

Sentry matches a file with its map by an ID that is made from the file's contents, so
the uploaded build and the deployed one must come from the same commit and the same
settings. Set every `NEXT_PUBLIC_*` value and `APP_ENV` in the workflow as in the
build you deploy. A file that differs keeps its shrunk stack.

The `docker` feature's image does not see your `.env`. To report browser errors from
it, add `ARG NEXT_PUBLIC_SENTRY_DSN` to the `builder` stage of the `Dockerfile`, above
the build, and pass it with `--build-arg`.

## Check it

Point both DSNs at a test project, add a route that throws, and call it. One event
must arrive, with your environment, your release, and the `request_id` of the
response's `X-Request-ID` header. Remove the route again.

## Remove it

`smokeforge remove error-tracking:sentry` needs a smokeforge newer than v0.3.13.
Older ones refuse, because they cannot take the dependencies out again.
