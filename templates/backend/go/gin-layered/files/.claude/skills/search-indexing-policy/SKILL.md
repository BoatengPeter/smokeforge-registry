---
name: search-indexing-policy
description: Which parts of a web project search engines may list, and how to make that true with robots.txt, noindex, X-Robots-Tag and sitemaps. Use when setting up or auditing a project's search visibility, when a private app, dashboard or staging site might be indexed, or when a public website needs to be found. For robots.txt syntax and AI crawler rules, use robots-txt.
---

# Search indexing policy

Two separate controls, and mixing them up is the usual bug:

| Control | Decides | Keeps an address out of results? |
| --- | --- | --- |
| **robots.txt** | Whether a crawler may **fetch** a path | No: a blocked address linked elsewhere is still listed, without a snippet |
| **noindex** (`<meta name="robots">` or the `X-Robots-Tag` header) | Whether a fetched page or file may be **listed** | Yes, once a crawler fetches it |

So a crawler must be **let in** to read a noindex. A path that relies on noindex is never disallowed in robots.txt.

## Steps

1. **Classify.** Give each part of the project one **kind** (table below), by who it's for. Done when every route group, including sign-in, API, files and previews, has a kind.
2. **Apply the recipe** for each kind. Done when every item of that recipe is in place.
3. **Sweep the leftovers.** Find docs, `.env.example` comments, READMEs and deployment checklists that still describe a sitemap, robots rule or crawl behaviour that no longer exists, and fix them. Done when a search for `sitemap`, `robots` and `noindex` finds only true statements.
4. **Check it live** with the checks below. Done when each passes against the deployed address.

| Kind | Who it's for | Listed? |
| --- | --- | --- |
| **Private** | Signed-in people: an app, dashboard, back office or admin | Nothing |
| **Public** | Anyone: a marketing site, docs, a blog, a shop front | Everything meant to be found |
| **Mixed** | Public pages plus a signed-in area on one domain | The public pages only |
| **Staging** | Any preview, staging or test deployment | Nothing, whatever the production kind |

## Recipes

### Private
- Every response sends `X-Robots-Tag: noindex, nofollow`: pages, files, PDFs, images and the API. The header covers what a meta tag can't.
- Every page also carries `<meta name="robots" content="noindex, nofollow">`, from the root layout or template.
- robots.txt lets crawlers in: `Allow: /`, disallowing only paths with nothing to read, such as `/api/`. No `Sitemap:` line.
- No sitemap.
- Sign-in pages are noindex too: people reach the app by its address, from its owner.

### Public
- Pages meant to be found have no noindex and are in the sitemap, with absolute canonical addresses.
- robots.txt allows crawling, names the sitemap, and disallows only paths with nothing to find (such as `/api/`). CSS, JS and images stay fetchable.
- noindex, with crawling still allowed, on pages with no value in results: thank-you, search results, cart and checkout, previews, sign-in and sign-up, error pages.

### Mixed
- The public recipe for public pages, and the private recipe scoped to the signed-in paths: the header and meta tag only there.
- The sitemap lists public pages only.
- Keep the signed-in area under one path prefix (or its own subdomain), so the scoping is one rule.

### Staging
- The header `X-Robots-Tag: noindex, nofollow` on every response, set by the environment (an env flag, or the proxy), so a production build can't inherit it by mistake.
- HTTP basic auth or an access gate as well, where the host allows it: noindex only asks.

## Files and storage
- Files served by the app get the header with everything else.
- Files in object storage (S3, R2, GCS) are served by short-lived signed links, or the bucket's custom domain adds the header through the CDN's response rules.

## Checks
- `curl -sI https://example.com/ | grep -i x-robots-tag`: shows `noindex, nofollow` on private and staging, and nothing on public pages.
- `curl -s https://example.com/robots.txt`: matches the kind's recipe.
- `curl -sI https://example.com/sitemap.xml`: not found on private; on public, lists every public page.
- In the page source, the robots meta tag matches the kind.
- After launch, Google Search Console's URL inspection agrees for one page of each kind.

Where to set the header and meta in Next.js, Express, Go, nginx, Caddy and Cloudflare: [SETTING-IT.md](SETTING-IT.md).
