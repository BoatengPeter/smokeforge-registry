# Setting it

Where each control goes, by stack. Set the header once, at the outermost layer the project owns; set it in the app as well when the proxy might change.

## Next.js (App Router)

- Header: in `next.config.ts`, `headers()` returning `{ source: "/(.*)", headers: [{ key: "X-Robots-Tag", value: "noindex, nofollow" }] }`. For Mixed, use the signed-in prefix as `source`, such as `/app/:path*`.
- Meta: in the root `layout.tsx` metadata, `robots: { index: false, follow: false }`; for Mixed, in the signed-in group's layout only.
- robots.txt: `src/app/robots.ts`. Sitemap: `src/app/sitemap.ts` (delete it for Private).
- Test: import `robots()`, the layout's `metadata` and `nextConfig.headers()` in a Jest test, and assert each.

## Express

```js
app.use((req, res, next) => { res.set("X-Robots-Tag", "noindex, nofollow"); next(); });
```

## Go (net/http or gin)

Add the header in the security-headers middleware next to `X-Content-Type-Options`, and assert it in that middleware's test.

## nginx

```nginx
add_header X-Robots-Tag "noindex, nofollow" always;
```

## Caddy

```caddy
header X-Robots-Tag "noindex, nofollow"
```

## Cloudflare

A Response Header Transform Rule: set `X-Robots-Tag` to `noindex, nofollow`, for the hostname (Staging, Private) or the path prefix (Mixed). This also covers an R2 bucket on a custom domain.
