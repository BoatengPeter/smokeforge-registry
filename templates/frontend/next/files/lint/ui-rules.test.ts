/** @jest-environment node */
import { ESLint } from "eslint";
import config from "../eslint.config.mjs";

// The project's own config, passed in because Jest cannot load an ES module
// config file by path.
const eslint = new ESLint({ overrideConfigFile: true, overrideConfig: config });

async function lint(code: string, filePath = "src/components/example.tsx") {
  const [result] = await eslint.lintText(code, { filePath });

  return result.messages
    .filter(({ fatal, ruleId }) => fatal || ruleId?.startsWith("no-restricted-"))
    .map(({ message }) => message);
}

const jsx = (element: string) => `export const Example = () => ${element};\n`;

describe("native controls", () => {
  it.each([
    ["a raw input", "<input name='q' />", "shadcn@latest add input"],
    ["a raw text input", '<input type="text" />', "shadcn@latest add input"],
    ["a raw input with a computed type", "<input type={kind} />", "shadcn@latest add input"],
    ["a button", "<button type='button' />", "shadcn@latest add button"],
    ["a select", "<select />", "shadcn@latest add select"],
    ["a textarea", "<textarea />", "shadcn@latest add textarea"],
    ["details", "<details />", "shadcn@latest add collapsible"],
    ["a datalist", "<datalist />", "shadcn@latest add command popover"],
    ["a checkbox", '<input type="checkbox" />', "shadcn@latest add checkbox"],
    ["a checkbox through Input", '<Input type="checkbox" />', "shadcn@latest add checkbox"],
    ["a radio", '<input type="radio" />', "shadcn@latest add radio-group"],
    ["a radio through Input", '<Input type="radio" />', "shadcn@latest add radio-group"],
    ["a file input", '<input type="file" />', "shadcn@latest add attachment"],
  ])("rejects %s", async (_name, element, command) => {
    expect(await lint(jsx(element))).toEqual([expect.stringContaining(command)]);
  });

  describe.each(["date", "time", "datetime-local", "month", "week"])("type %s", (type) => {
    it.each([
      ["input", `<input type="${type}" />`],
      ["Input", `<Input type="${type}" />`],
      ["an expression", `<Input type={"${type}"} />`],
      ["a condition", `<Input type={exact ? "${type}" : "text"} />`],
    ])("is rejected on %s", async (_name, element) => {
      expect(await lint(jsx(element))).toEqual([
        expect.stringContaining("shadcn@latest add calendar popover"),
      ]);
    });
  });

  it.each([
    ["an import", 'import { NativeSelect } from "@/components/ui/native-select";'],
    ["a relative import", 'import { NativeSelect } from "./ui/native-select";'],
    ["a re-export", 'export { NativeSelect } from "@/components/ui/native-select";'],
    ["a dynamic import", 'export const load = () => import("@/components/ui/native-select");'],
  ])("rejects native-select through %s", async (_name, code) => {
    expect(await lint(code)).toEqual([expect.stringContaining("shadcn@latest add select")]);
  });

  it.each([
    ["a hidden input", '<input type="hidden" name="token" />'],
    ["a hidden input as an expression", '<input type={"hidden"} name="token" />'],
    ["shadcn Input", '<Input type="email" />'],
    ["shadcn Input for a file", '<Input type="file" />'],
    ["shadcn controls", "<><Button /><Select /><Textarea /><Checkbox /><RadioGroup /></>"],
    ["a comparison with a date kind", '<Input type={kind === "date" ? "text" : "email"} />'],
  ])("allows %s", async (_name, element) => {
    expect(await lint(jsx(element))).toEqual([]);
  });

  it("allows native elements inside the shadcn primitives", async () => {
    const code = [
      'import { NativeSelect } from "./native-select";',
      jsx('<><NativeSelect /><button /><input type="date" /><select /><textarea /><details /></>'),
      'export const month = (date: Date) => date.toLocaleString("default", { month: "short" });',
    ].join("\n");

    expect(await lint(code, "src/components/ui/calendar.tsx")).toEqual([]);
  });
});

describe("the landing page", () => {
  const page = ["src/components/services-carousel.tsx", "src/components/site-menu.tsx"];

  it.each(page)("allows a raw button in %s", async (filePath) => {
    expect(await lint(jsx("<button type='button' />"), filePath)).toEqual([]);
  });

  it.each(page)("still rejects every other native control in %s", async (filePath) => {
    expect(await lint(jsx("<select />"), filePath)).toHaveLength(1);
    expect(await lint("export const text = new Date(0).toLocaleString();", filePath)).toHaveLength(1);
  });
});

describe("date formatting", () => {
  const calls = [
    ["toLocaleDateString", "export const text = new Date(0).toLocaleDateString();"],
    ["toLocaleTimeString", "export const text = new Date(0).toLocaleTimeString();"],
    ["toLocaleString", "export const text = new Date(0).toLocaleString();"],
    ["an optional call", "export const text = (date?: Date) => date?.toLocaleDateString();"],
    ["new Intl.DateTimeFormat", 'export const format = new Intl.DateTimeFormat("en-US");'],
    ["Intl.DateTimeFormat()", "export const { timeZone } = Intl.DateTimeFormat().resolvedOptions();"],
  ];

  it.each(calls)("rejects %s", async (_name, code) => {
    expect(await lint(code, "src/lib/example.ts")).toEqual([
      expect.stringContaining("@/lib/format/date"),
    ]);
  });

  it.each(calls)("allows %s in the shared formatter", async (_name, code) => {
    expect(await lint(code, "src/lib/format/date.ts")).toEqual([]);
  });

  it("allows a number format", async () => {
    const code = 'export const price = new Intl.NumberFormat("en-US").format(1);';

    expect(await lint(code, "src/lib/example.ts")).toEqual([]);
  });

  it("still rejects native controls in the shared formatter's folder", async () => {
    expect(await lint(jsx("<select />"), "src/lib/format/date.tsx")).toHaveLength(1);
  });
});
