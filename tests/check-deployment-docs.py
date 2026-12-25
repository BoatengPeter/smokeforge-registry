#!/usr/bin/env python3
"""Check DEPLOYMENT.md ("Before you go live") and FEATURES.md.

Usage: check-deployment-docs.py REGISTRY            the overlays in manifest.yaml
       check-deployment-docs.py REGISTRY PROJECT... generated projects as well

Names of environment variables are compared with the code that reads them, so a
renamed setting and its checklist item fail together. Needs PyYAML.
"""

import json
import os
import re
import sys
from urllib.parse import unquote

import yaml

TITLE = "# Before you go live"
FEATURES_HEADER = "| Feature | Status | Where | Notes |"
# Nothing to do at deployment: development tools, UI state, and behaviour that
# works the same everywhere. Every other overlay must add a checklist item.
NOTHING_TO_DEPLOY = {
    "overlays/backend/go/compression/gzip",
    "overlays/backend/rust/compression/gzip",
    "overlays/backend/go/sync/library",
    "overlays/backend/rust/sync/library",
    "overlays/next/state/zustand",
    "overlays/next/data/tanstack-query",
    "overlays/next/testing/e2e",
    "overlays/desktop/electron/state/zustand",
    "overlays/desktop/electron/data/tanstack-query",
    "overlays/desktop/electron/testing/e2e",
    "overlays/desktop/electron/sync/library-client",
    "overlays/desktop/electron/shell/tray",
    # These only connect the apps, whose own overlays add the items.
    "overlays/workspace/fullstack/docker",
    "overlays/workspace/fullstack/observability",
    "overlays/workspace/mobile/docker",
}
SECTIONS = {
    "API": "apps/api",
    "Web app": "apps/web",
    "Desktop app": "apps/desktop",
    "Android app": "apps/android",
    "iOS app": "apps/ios",
}
SKIPPED = {".git", ".agents", ".claude", "node_modules", "target", ".next"}
ENV_NAME = re.compile(r"\b[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+\b(?!\.md)")
# Settings of the services beside an app, which its own code never reads.
OF_SERVICES = {"MEILI_ENV"}
CODE = re.compile(r"`([^`\n]+)`")
LINK = re.compile(r"\]\(([^)\s]+)\)")
PATH = re.compile(r"^\.?[A-Za-z_][\w.@-]*(?:/[\w.@-]+)*/?$")
MARKER = re.compile(r"<!--.*?-->", re.S)
COMMENT = ("//", "# ", "* ", "<!--")


def read(path):
    with open(path, encoding="utf-8", errors="ignore") as file:
        return file.read()


def slug(heading):
    text = re.sub(r"[`*]|\]\([^)]*\)|\[", "", heading).strip().lower()
    return re.sub(r"[^\w\- ]", "", text).replace(" ", "-")


def anchors(path):
    return {slug(line.lstrip("#")) for line in read(path).splitlines() if re.match(r"#{1,6} ", line)}


def checklist(text):
    """Yields (section, item) for each `- [ ]` item, continuation lines included."""
    section, item = "", None
    for line in MARKER.sub("<!---->", text).splitlines() + ["#"]:
        if item is not None:
            if line.startswith("  ") and line.strip():
                item += "\n" + line
                continue
            yield section, item
            item = None
        if line.startswith("## "):
            section = line[3:].strip()
        if re.match(r"\s*[-*] \[[ xX]\]", line):
            item = line


# `process.env.NAME`, or a key of a validation schema.
TYPESCRIPT = re.compile(r"\benv\.([A-Z][A-Z0-9_]+)|^\s*([A-Z][A-Z0-9_]+): ?", re.M)
# Where each language reads a setting. A name in a message or a comment does not count.
READS = {
    ".go": re.compile(r'env:"([A-Z][A-Z0-9_]+)|(?:Getenv|LookupEnv)\("([A-Z][A-Z0-9_]+)"'),
    ".rs": re.compile(r'^\s*pub ([a-z][a-z0-9_]+): |\bvar(?:_os)?\("([A-Z][A-Z0-9_]+)"', re.M),
    ".ts": TYPESCRIPT,
    ".tsx": TYPESCRIPT,
}


class Sources:
    """The settings an app reads, and those its .env.example files declare."""

    def __init__(self):
        self.cache = {}

    def load(self, directory):
        if directory not in self.cache:
            self.cache[directory] = self.collect(directory)
        return self.cache[directory]

    def collect(self, directory):
        used, workflows, declared = set(), set(), set()
        for current, names, files in os.walk(directory):
            names[:] = [name for name in names if name not in SKIPPED]
            for name in files:
                path = os.path.join(current, name)
                relative = os.path.relpath(path, directory)
                suffix = os.path.splitext(name)[1]
                if name == ".env.example":
                    declared |= set(re.findall(r"^#? ?([A-Z][A-Z0-9_]+)=", read(path), re.M))
                elif re.search(r"(_test|\.test|\.spec)\.\w+$", name):
                    continue
                elif suffix in READS:
                    for groups in READS[suffix].findall(read(path)):
                        used.add(("".join(groups)).upper())
                elif ".github/workflows/" in relative:
                    workflows |= set(ENV_NAME.findall(read(path)))
                elif suffix == ".kts" or name == "project.yml" or "deploy/postgres/" in relative:
                    lines = read(path).splitlines()
                    used |= set(ENV_NAME.findall("\n".join(l for l in lines if not l.lstrip().startswith(COMMENT))))
        return used, workflows, declared


SOURCES = Sources()


def check_names(project, app, text, where):
    used, workflows, declared = SOURCES.load(os.path.join(project, app))
    # Phone and desktop apps have build settings, which no .env.example lists.
    state = json.loads(read(os.path.join(project, ".smokeforge.json")))
    stacks = [target["stack"] for target in state["targets"] if target["path"] in (app, ".")]
    documented = any(stack == "next" or stack.startswith(("go/", "rust/")) for stack in stacks)
    for name in sorted(set(ENV_NAME.findall(MARKER.sub("", text))) - OF_SERVICES):
        if name not in used:
            if name not in workflows:
                yield f"{where}: {name} is read by no code"
        elif documented and name not in declared:
            yield f"{where}: {name} is missing from .env.example"


def check_targets(project, document, text):
    """Every link and every path in inline code must exist."""
    base = os.path.dirname(document)
    where = os.path.relpath(document, os.path.dirname(project))
    text = MARKER.sub("", text)
    for link in LINK.findall(text):
        if re.match(r"[a-z]+:", link):
            continue
        target, _, fragment = unquote(link).partition("#")
        path = os.path.normpath(os.path.join(base, target)) if target else document
        if not os.path.exists(path):
            yield f"{where}: broken link {link}"
        elif fragment and path.endswith(".md") and fragment not in anchors(path):
            yield f"{where}: no heading for {link}"
    for code in CODE.findall(re.sub(r"\[[^\]]*\]\([^)]*\)", "", text)):
        # A person copies .env from .env.example, so it may be missing.
        path = os.path.join(base, code + ".example" if code.endswith("/.env") else code)
        if "/" in code and PATH.match(code) and not os.path.exists(path):
            yield f"{where}: no such path {code}"


def check_features(project, document):
    where = os.path.relpath(document, os.path.dirname(project))
    text = read(document)
    lines = text.splitlines()
    if FEATURES_HEADER not in lines:
        yield f"{where}: needs the table {FEATURES_HEADER}"
        return
    start = lines.index(FEATURES_HEADER)
    if re.search(r"planned`|in progress|removed`", "\n".join(lines[:start])):
        yield f"{where}: the rules must allow finished features only"
    rows = []
    for line in lines[start + 2 :]:
        if not line.startswith("|"):
            break
        rows.append(line)
    if len(rows) != sum(line.startswith("|") for line in lines) - 2:
        yield f"{where}: something splits the table"
    seen = set()
    for row in rows:
        cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", MARKER.sub("", row))[1:-1]]
        if len(cells) != 4:
            yield f"{where}: needs four cells: {row}"
            continue
        if cells[1] != "done":
            yield f"{where}: {cells[0]} is {cells[1]!r}, not done"
        if not CODE.search(cells[2]) and not LINK.search(cells[2]):
            yield f"{where}: {cells[0]} does not say where it lives"
        if cells[0] in seen:
            yield f"{where}: {cells[0]} is listed twice"
        seen.add(cells[0])
        for code in CODE.findall(cells[2]):
            if not os.path.exists(os.path.join(os.path.dirname(document), code)):
                yield f"{where}: no such path {code}"
    yield from check_targets(project, document, text)
    yield from check_names(project, os.path.relpath(os.path.dirname(document), project), text, where)


def check_project(project):
    state = json.loads(read(os.path.join(project, ".smokeforge.json")))
    name = os.path.basename(project)
    apps = [target["path"] for target in state["targets"] if target["path"] != "."]
    for app in ["."] + apps:
        document = os.path.normpath(os.path.join(project, app, "FEATURES.md"))
        if os.path.isfile(document):
            yield from check_features(project, document)
        else:
            yield f"{name}: no {app}/FEATURES.md"

    root = os.path.join(project, "DEPLOYMENT.md")
    if not os.path.isfile(root):
        yield f"{name}: no DEPLOYMENT.md"
        return
    text = read(root)
    if text.splitlines()[0] != TITLE:
        yield f"{name}: DEPLOYMENT.md must start with {TITLE!r}"
    if "\n> **" not in text.split("\n## ")[0]:
        yield f"{name}: DEPLOYMENT.md needs a callout before its first section"
    if "{{" in text:
        yield f"{name}: DEPLOYMENT.md has an unrendered template expression"
    yield from check_targets(project, root, text)

    items = list(checklist(text))
    for section, item in items:
        title = item.splitlines()[0]
        if not re.match(r"- \[ \] \*\*", title):
            yield f"{name}: an item must start with '- [ ] **': {title}"
        if not re.search(r"^ {6}Check: \S", item, re.M):
            yield f"{name}: no 'Check:' line: {title}"
    sections = {section for section, _ in items}
    for app in apps:
        if not any(SECTIONS.get(section) == app for section in sections):
            yield f"{name}: DEPLOYMENT.md has no section for {app}"
        document = os.path.join(project, app, "DEPLOYMENT.md")
        if not os.path.isfile(document):
            yield f"{name}: no {app}/DEPLOYMENT.md"
        elif list(checklist(read(document))) or "](../../DEPLOYMENT.md" not in read(document):
            yield f"{name}: {app}/DEPLOYMENT.md must only point to the root checklist"
        else:
            yield from check_targets(project, document, read(document))
    for block in re.split(r"^(?=## )", text, flags=re.M):
        heading = block.splitlines()[0].removeprefix("## ").strip()
        app = SECTIONS.get(heading, ".") if apps else "."
        if app != "." and app not in apps:
            yield f"{name}: DEPLOYMENT.md has a section for {heading}, which is not here"
            continue
        yield from check_names(project, app, block, f"{name}: DEPLOYMENT.md")

    for directory, names, files in os.walk(project):
        names[:] = [entry for entry in names if entry not in SKIPPED]
        for file in files:
            path = os.path.join(directory, file)
            if "docs/DEPLOYMENT.md" in read(path):
                yield f"{os.path.relpath(path, os.path.dirname(project))}: names docs/DEPLOYMENT.md, which moved"


def sections_of(project):
    """The checklist items of each app, without the prefix of its folder."""
    result = {}
    document = os.path.join(project, "DEPLOYMENT.md")
    if not os.path.isfile(document):
        return result
    for section, item in checklist(read(document)):
        app = SECTIONS.get(section)
        if app:
            text = item.replace(app + "/", "")
            result.setdefault(section, {})[text.split("**")[1]] = re.sub(r"\s+", " ", text)
    return result


def check_same_items(projects):
    """A base item reads the same in a standalone app and in every workspace."""
    alone, workspaces = {}, []
    for project in projects:
        state = json.loads(read(os.path.join(project, ".smokeforge.json")))
        sections = sections_of(project)
        if state["targets"][0]["path"] == ".":
            for items in sections.values():
                known = alone.setdefault(state["targets"][0]["stack"], {})
                for title, text in items.items():
                    known.setdefault(title, set()).add(text)
            continue
        workspaces.append((project, state, sections))
    for project, state, sections in workspaces:
        for target in state["targets"]:
            section = next(key for key, app in SECTIONS.items() if app == target["path"])
            expected = alone.get(target["stack"], {})
            for title, text in sections.get(section, {}).items():
                if text not in expected.get(title, {text}):
                    yield (
                        f"{os.path.basename(project)}: {section}: {title!r} differs from "
                        f"a standalone {target['stack']}"
                    )
    for project, state, sections in workspaces:
        for target in state["targets"]:
            section = next(key for key, app in SECTIONS.items() if app == target["path"])
            for other, other_state in standalone_bare(projects):
                if other_state["targets"][0]["stack"] != target["stack"]:
                    continue
                missing = set(sections_of(other).get(section, {})) - set(sections.get(section, {}))
                for title in sorted(missing):
                    yield f"{os.path.basename(project)}: {section}: {title!r} is missing"


def standalone_bare(projects):
    for project in projects:
        state = json.loads(read(os.path.join(project, ".smokeforge.json")))
        target = state["targets"][0]
        if target["path"] == "." and not target["features"]:
            yield project, state


def overlays(manifest):
    """Yields (feature, stack, directory) for every overlay of a feature."""
    for feature in manifest["features"]:
        for variant in feature.get("variants") or [feature]:
            name = feature["id"] if variant is feature else f"{feature['id']}:{variant['id']}"
            for stack, directory in (variant.get("overlays") or {}).items():
                yield name, stack, directory


def check_overlays(registry, manifest):
    for directory in sorted({directory for _, _, directory in overlays(manifest)}):
        overlay = yaml.safe_load(read(os.path.join(registry, directory, "overlay.yaml")))
        items, rows, secrets = "", 0, []
        for operation in overlay["ops"]:
            for kind in ("insertBefore", "insertAfter"):
                insert = operation.get(kind)
                if insert and insert["file"] == "DEPLOYMENT.md":
                    items += insert["content"] + "\n"
                    if insert.get("scope") != "project":
                        yield f"{directory}: DEPLOYMENT.md needs 'scope: project'"
            rows += "insertRow" in operation and operation["insertRow"]["file"] == "FEATURES.md"
            if operation.get("env", {}).get("secret"):
                secrets.append(operation["env"]["key"])
        if rows != 1:
            yield f"{directory}: needs one insertRow in FEATURES.md, has {rows}"
        if directory in NOTHING_TO_DEPLOY:
            if items:
                yield f"{directory}: has checklist items, so take it out of NOTHING_TO_DEPLOY"
        elif "- [ ] **" not in items:
            yield f"{directory}: adds no item to DEPLOYMENT.md"
        for secret in secrets:
            if secret not in items:
                yield f"{directory}: DEPLOYMENT.md does not name the secret {secret}"


def check_coverage(manifest, projects):
    generated = set()
    for project in projects:
        state = json.loads(read(os.path.join(project, ".smokeforge.json")))
        for target in state["targets"]:
            generated |= {(feature, target["stack"]) for feature in target["features"]}
        paths = [target["path"] for target in state["targets"]]
        root = "workspace/monorepo" if state["kind"] == "workspace" else "workspace/fullstack"
        if root == "workspace/fullstack" and "apps/web" not in paths:
            root = "workspace/mobile"
        generated |= {(feature, root) for feature in state.get("rootFeatures") or []}
    for name, stack, _ in overlays(manifest):
        if (name, stack) not in generated:
            yield f"no generated project has {name} on {stack}"


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: check-deployment-docs.py REGISTRY [PROJECT...]")
    registry = os.path.abspath(sys.argv[1])
    projects = [os.path.abspath(path) for path in sys.argv[2:]]
    manifest = yaml.safe_load(read(os.path.join(registry, "manifest.yaml")))
    problems = list(check_overlays(registry, manifest))
    for project in projects:
        problems += check_project(project)
    if len(projects) > 1:
        problems += check_same_items(projects)
        problems += check_coverage(manifest, projects)
    for problem in dict.fromkeys(problems):
        print(f"  {problem}", file=sys.stderr)
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
