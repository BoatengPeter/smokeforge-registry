"""Checks what a running Next.js app tells search engines.

Usage: search_visibility.py URL public|private|staging

public: listed. private: a private app. staging: a public app built with
SEARCH_NOINDEX=true, which keeps its sitemap but asks not to be listed.
"""

import re
import sys
import urllib.error
import urllib.request

NOINDEX = "noindex, nofollow"


def fetch(url):
    try:
        with urllib.request.urlopen(url, timeout=15) as response:
            return response.status, response.headers.get("X-Robots-Tag"), response.read().decode(errors="ignore")
    except urllib.error.HTTPError as error:
        with error:
            return error.code, error.headers.get("X-Robots-Tag"), error.read().decode(errors="ignore")


def problems(base, kind):
    want = None if kind == "public" else NOINDEX
    for path in ("/", "/robots.txt", "/sitemap.xml", "/api/health", "/icon.svg", "/no-such-page"):
        _, header, _ = fetch(base + path)
        if header != want:
            yield f"{path}: X-Robots-Tag is {header!r}, want {want!r}"

    _, _, page = fetch(base + "/")
    meta = re.findall(r'<meta name="robots" content="([^"]*)"', page)
    if meta != ([NOINDEX] if kind == "private" else []):
        yield f"/: robots meta tags are {meta}"

    _, _, robots = fetch(base + "/robots.txt")
    lines = [line.strip() for line in robots.splitlines() if line.strip()]
    if "Allow: /" not in lines or [line for line in lines if line.startswith("Disallow:")] != ["Disallow: /api/"]:
        yield f"robots.txt must allow / and disallow only /api/: {lines}"
    if any(line.startswith("Sitemap:") for line in lines) != (kind != "private"):
        yield f"robots.txt is wrong about a sitemap: {lines}"

    status, _, _ = fetch(base + "/sitemap.xml")
    if status != (404 if kind == "private" else 200):
        yield f"/sitemap.xml answers {status}"


def main():
    base, kind = sys.argv[1:]
    found = list(problems(base.rstrip("/"), kind))
    for problem in found:
        print(f"{kind}: {problem}", file=sys.stderr)
    if found:
        sys.exit(1)
    print(f"ok  a {kind} app tells search engines the right thing")


if __name__ == "__main__":
    main()
