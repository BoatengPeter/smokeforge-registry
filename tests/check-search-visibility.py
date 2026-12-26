#!/usr/bin/env python3
"""Check that a generated project's web app has one search visibility everywhere.

Usage: check-search-visibility.py public|private PROJECT...

Reads the code, the agent files, the checklist, and every other document: none may
describe a sitemap, a header, or a setting that the project does not have. The running
app is checked by contract/search_visibility.py.
"""

import os
import re
import sys

SKIPPED = {".git", ".agents", ".claude", "node_modules", ".next", ".smokeforge"}
NO_SITEMAP = re.compile(r"\bno[ -]`?sitemap|sitemap\.xml.*\b404\b", re.I)


def read(path):
    with open(path, encoding="utf-8", errors="ignore") as file:
        return file.read()


def flat(text):
    return re.sub(r"\s+", " ", text)


def check(kind, project):
    workspace = os.path.isdir(os.path.join(project, "apps", "web"))
    web = os.path.join(project, "apps", "web") if workspace else project
    private = kind == "private"

    robots = read(os.path.join(web, "src/app/robots.ts"))
    if 'allow: "/"' not in robots or 'disallow: ["/api/"]' not in robots:
        yield "robots.ts must allow / and disallow only /api/"
    if ("sitemap:" in robots) == private:
        yield f"robots.ts is wrong about a sitemap for a {kind} app"
    if os.path.exists(os.path.join(web, "src/app/sitemap.ts")) == private:
        yield f"src/app/sitemap.ts is wrong for a {kind} app"
    if ("robots: { index: false, follow: false }" in read(os.path.join(web, "src/app/layout.tsx"))) != private:
        yield f"the robots metadata of layout.tsx is wrong for a {kind} app"
    config = read(os.path.join(web, "next.config.ts"))
    if '{ key: "X-Robots-Tag", value: "noindex, nofollow" }' not in config:
        yield "next.config.ts has no X-Robots-Tag"
    # Only a public app needs the flag that hides its staging deployment.
    for name in ("next.config.ts", "src/lib/env.ts", ".env.example", "README.md", "docs/HOSTING.md"):
        if ("SEARCH_NOINDEX" in read(os.path.join(web, name))) == private:
            yield f"{name} is wrong about SEARCH_NOINDEX for a {kind} app"

    for name in ("AGENTS.md", "CLAUDE.md", "CONTEXT.md"):
        if f"This app is **{kind}**" not in flat(read(os.path.join(web, name))):
            yield f"{name} of the web app does not say that it is {kind}"
        if workspace and f"`apps/web` is **{kind}**" not in flat(read(os.path.join(project, name))):
            yield f"{name} of the workspace does not say that apps/web is {kind}"
    if f"This app is **{kind}**" not in flat(read(os.path.join(web, "docs/HOSTING.md"))):
        yield f"HOSTING.md does not say that the app is {kind}"
    checklist = flat(read(os.path.join(project, "DEPLOYMENT.md")))
    if f"The web app is **{kind}**" not in checklist or "**Staging is not listed.**" not in checklist:
        yield f"DEPLOYMENT.md has no items for a {kind} app"

    if private:
        for directory, names, files in os.walk(project):
            names[:] = [name for name in names if name not in SKIPPED]
            for name in files:
                if name == "no-sitemap.test.ts":
                    continue
                path = os.path.join(directory, name)
                for number, line in enumerate(read(path).splitlines(), 1):
                    if "SEARCH_NOINDEX" in line or ("sitemap" in line.lower() and not NO_SITEMAP.search(line)):
                        yield f"{os.path.relpath(path, project)}:{number}: not true of a private app: {line.strip()}"


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in ("public", "private"):
        sys.exit("usage: check-search-visibility.py public|private PROJECT...")
    failed = False
    for project in sys.argv[2:]:
        for problem in check(sys.argv[1], project):
            print(f"  {os.path.basename(os.path.normpath(project))}: {problem}", file=sys.stderr)
            failed = True
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
