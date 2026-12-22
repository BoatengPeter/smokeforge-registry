#!/usr/bin/env python3
"""Fail when a relative .md link in a generated project points at no file.

Usage: check-doc-links.py PROJECT...

Skips agent skills (vendored copies, pinned by hash) and code blocks.
"""

import os
import re
import sys
from urllib.parse import unquote

SKIPPED = {".git", ".next", ".smokeforge", "node_modules", "target"}
FENCE = re.compile(r"^ {0,3}(```+|~~~+).*?(?:^ {0,3}\1[`~]*\s*$|\Z)", re.M | re.S)
CODE_SPAN = re.compile(r"`[^`\n]*`")
INLINE = re.compile(r"\]\(\s*<?([^)>\s]+)>?(?:\s+[\"'][^)]*)?\)")
REFERENCE = re.compile(r"^ {0,3}\[[^\]]+\]:\s*<?([^>\s]+)", re.M)
SCHEME = re.compile(r"[a-zA-Z][a-zA-Z0-9+.-]*:|//")


def documents(project):
    for directory, names, files in os.walk(project):
        names[:] = [
            name
            for name in names
            if name not in SKIPPED
            and not (name == "skills" and os.path.basename(directory) in {".agents", ".claude"})
        ]
        yield from (os.path.join(directory, name) for name in files if name.endswith(".md"))


def broken_links(project):
    for document in documents(project):
        with open(document, encoding="utf-8") as file:
            text = CODE_SPAN.sub("", FENCE.sub("", file.read()))
        for link in INLINE.findall(text) + REFERENCE.findall(text):
            target = unquote(link.split("#")[0].split("?")[0])
            if not target.endswith(".md") or SCHEME.match(target):
                continue
            base = project if target.startswith("/") else os.path.dirname(document)
            if not os.path.isfile(os.path.join(base, target.lstrip("/"))):
                yield f"{os.path.relpath(document, os.path.dirname(project))}: {link}"


def main():
    projects = [os.path.abspath(path) for path in sys.argv[1:]]
    if not projects:
        sys.exit("usage: check-doc-links.py PROJECT...")
    for project in projects:
        if not any(documents(project)):
            sys.exit(f"no .md files in {project}")
    broken = sorted(link for project in projects for link in broken_links(project))
    for link in broken:
        print(f"  broken link: {link}", file=sys.stderr)
    sys.exit(1 if broken else 0)


if __name__ == "__main__":
    main()
