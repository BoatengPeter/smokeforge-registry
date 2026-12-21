/** @jest-environment node */

import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { PROBE_ROUTES } from "@/lib/api/probes";

// withApi cannot see which pattern matched, so each Route Handler names its own
// route. This keeps that name in step with the folder it lives in.
const APP = path.join(process.cwd(), "src", "app");

function routeFiles(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(directory, entry.name);

    if (entry.isDirectory()) {
      return routeFiles(full);
    }

    return entry.name === "route.ts" ? [full] : [];
  });
}

// The URL pattern a route.ts folder serves: route groups such as "(admin)"
// are not part of the URL.
function folderPattern(file: string): string {
  const segments = path
    .relative(APP, path.dirname(file))
    .split(path.sep)
    .filter((segment) => !/^\(.*\)$/.test(segment));

  return `/${segments.join("/")}`;
}

describe("Route Handlers", () => {
  const files = routeFiles(path.join(APP, "api"));

  it("finds the Route Handlers", () => {
    expect(files.length).toBeGreaterThan(0);
  });

  it.each(files.map((file) => [path.relative(process.cwd(), file), file]))(
    "%s names its own route in withApi",
    (_, file) => {
      const routes = [...readFileSync(file, "utf8").matchAll(/withApi\(\s*["'`]([^"'`]+)["'`]/g)].map(
        (match) => match[1],
      );

      for (const route of routes) {
        expect(route).toBe(folderPattern(file));
      }
    },
  );

  it("lists every probe in PROBE_ROUTES", () => {
    const probes = files.filter((file) => /probe:\s*true/.test(readFileSync(file, "utf8")));

    expect(probes.map(folderPattern).sort()).toEqual([...PROBE_ROUTES].sort());
  });
});
