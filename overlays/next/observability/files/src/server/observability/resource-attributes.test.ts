/** @jest-environment node */
import { createLogger } from "@/server/logger";
import { parseResourceAttributes } from "@/server/observability/resource-attributes";

function parse(list: string) {
  const lines: Record<string, unknown>[] = [];
  const logger = createLogger(
    { env: "staging", level: "info", service: "web", version: "1.0.0" },
    { write: (line: string) => lines.push(JSON.parse(line)) },
  );

  return { attributes: parseResourceAttributes(list, logger), lines };
}

it("decodes values, splits at the first = and ignores blank entries", () => {
  const { attributes, lines } = parse("team=core, city = S%C3%A3o%20Paulo ,sum=a=b,,");

  expect(attributes).toEqual({ team: "core", city: "São Paulo", sum: "a=b" });
  expect(lines).toEqual([]);
});

it("skips only the malformed entries, and warns without quoting them", () => {
  const { attributes, lines } = parse("team=core,novalue,=empty,bad=%zz,latin=%ff,zone=a");

  expect(attributes).toEqual({ team: "core", zone: "a" });
  expect(lines.map(({ level, msg, position, reason }) => ({ level, msg, position, reason }))).toEqual(
    [
      [2, "not key=value"],
      [3, "not key=value"],
      [4, "invalid percent-encoding"],
      [5, "invalid percent-encoding"],
    ].map(([position, reason]) => ({
      level: "warn",
      msg: "ignored malformed OTEL_RESOURCE_ATTRIBUTES entry",
      position,
      reason,
    })),
  );
  expect(JSON.stringify(lines)).not.toMatch(/novalue|%zz|latin/);
});

it("keeps an empty value and the last duplicate", () => {
  expect(parse("service.instance.id=,team=first,team=last").attributes).toEqual({
    "service.instance.id": "",
    team: "last",
  });
});
