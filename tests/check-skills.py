#!/usr/bin/env python3
"""Check the shared skills that need a note telling agents when to invoke them.

Usage: check-skills.py REGISTRY            every template in SHIPPED
       check-skills.py REGISTRY PROJECT... generated projects as well

Both copies of a skill must be byte for byte the pinned version, skills-lock.json must
record it, and AGENTS.md, CLAUDE.md, and CONTEXT.md must each have a list item that
names the skill and says to invoke it.
"""

import hashlib
import json
import os
import re
import sys

# sha256 over each file's path and contents, in path order. After a deliberate update of
# a skill, change the hash here and in every skills-lock.json.
HASHES = {
    "loading-and-empty-states": "fbc6708eea3d2439e5474a5c53c73c073df23c3d0c62d25512dd347585780fd7",
    "search-indexing-policy": "24b3376aad5308a914a72d8b81e156b63a3d8e57f35c1cff6142833bfff0a861",
}
GO = [f"backend/go/gin-{shape}" for shape in ("flat", "layered", "hexagonal", "ddd")]
SHIPPED = {
    "loading-and-empty-states": [
        "frontend/next",
        "desktop/electron",
        "workspace/fullstack",
        "workspace/monorepo",
    ],
    "search-indexing-policy": [
        "frontend/next",
        *GO,
        "backend/rust/axum",
        "workspace/fullstack",
        "workspace/mobile",
        "workspace/monorepo",
    ],
}
# A skill that another one points to ships beside it.
NEEDS = {"search-indexing-policy": "robots-txt"}
NOTES = ("AGENTS.md", "CLAUDE.md", "CONTEXT.md")


def read(path):
    with open(path, encoding="utf-8") as file:
        return file.read()


def tree_hash(directory):
    paths = []
    for current, _, files in os.walk(directory):
        paths += [os.path.relpath(os.path.join(current, name), directory) for name in files]
    digest = hashlib.sha256()
    for path in sorted(paths):
        digest.update(path.encode())
        with open(os.path.join(directory, path), "rb") as file:
            digest.update(file.read())
    return digest.hexdigest()


def items(text):
    """List items, each on one line."""
    for item in re.findall(r"^- .*(?:\n  .*)*", text, re.M):
        yield re.sub(r"\s+", " ", item)


def is_note(item, skill):
    return all(
        part in item
        for part in (f"invoke the `{skill}` skill", "Skill tool", f"`.agents/skills/{skill}/SKILL.md`", "Before ")
    )


def check(files, where, skill):
    for agent in (".agents", ".claude"):
        directory = os.path.join(files, agent, "skills", skill)
        if not os.path.isdir(directory):
            yield f"{where}: no {agent}/skills/{skill}"
        elif tree_hash(directory) != HASHES[skill]:
            yield f"{where}: {agent}/skills/{skill} is not the pinned version"
        needed = NEEDS.get(skill)
        if needed and not os.path.isfile(os.path.join(files, agent, "skills", needed, "SKILL.md")):
            yield f"{where}: {agent}/skills/{skill} points to {needed}, which is not here"

    locked = json.loads(read(os.path.join(files, "skills-lock.json")))["skills"]
    entry = locked.get(skill, {})
    if entry.get("sourceType") != "local" or entry.get("computedHash") != HASHES[skill]:
        yield f"{where}: skills-lock.json must record {skill} as local, with its hash"
    if NEEDS.get(skill) and NEEDS[skill] not in locked:
        yield f"{where}: skills-lock.json does not record {NEEDS[skill]}"

    for name in NOTES:
        path = os.path.join(files, name)
        if not os.path.isfile(path):
            path += ".tmpl"
        if not any(is_note(item, skill) for item in items(read(path))):
            yield f"{where}: {name} does not say when to invoke {skill}"


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: check-skills.py REGISTRY [PROJECT...]")
    templates = os.path.join(sys.argv[1], "templates")
    problems = []
    for skill, shipped in SHIPPED.items():
        for template in shipped:
            problems += check(os.path.join(templates, template, "files"), template, skill)
        for current, names, _ in os.walk(templates):
            if skill in names:
                template = os.path.relpath(current, templates).split("/files/")[0]
                if template not in shipped:
                    problems.append(f"{template}: ships {skill}; add it to SHIPPED")
    for project in sys.argv[2:]:
        for app in (".", *(f"apps/{name}" for name in ("api", "web", "desktop", "android", "ios"))):
            for skill in HASHES:
                files = os.path.normpath(os.path.join(project, app))
                if os.path.isdir(os.path.join(files, ".agents", "skills", skill)):
                    problems += check(files, os.path.relpath(files, os.path.dirname(os.path.abspath(project))), skill)
    for problem in dict.fromkeys(problems):
        print(f"  {problem}", file=sys.stderr)
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
