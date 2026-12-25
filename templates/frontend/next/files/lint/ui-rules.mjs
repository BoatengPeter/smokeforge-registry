// The UI rules of CONTEXT.md, as lint errors: no native controls, and one date
// formatter. Every message names the shadcn replacement and how to add it.
// src/components/ui is exempt, because shadcn primitives wrap native elements.

const add = (components) => `add it with \`pnpm dlx shadcn@latest add ${components}\``;

const DATE_TYPES = "date|time|datetime-local|month|week";

// The type of an <input> or <Input>, also inside an expression such as
// {exact ? "date" : "text"}. A value that is only compared is not a type.
const typeIs = (types) =>
  `JSXAttribute[name.name="type"] Literal[value=/^(${types})$/]:not(BinaryExpression > Literal)`;

const inputOfType = (name, types) => `JSXOpeningElement[name.name=${name}] > ${typeIs(types)}`;

const ANY_INPUT = "/^(input|\\w*Input)$/";

const nativeControls = [
  {
    selector: [
      'JSXOpeningElement[name.name="input"]',
      `:not(:has(${typeIs(`${DATE_TYPES}|checkbox|radio|file`)}))`,
      ':not(:has(JSXAttribute[name.name="type"][value.value="hidden"]))',
      ':not(:has(JSXAttribute[name.name="type"][value.expression.value="hidden"]))',
    ].join(""),
    message: `Use the shadcn Input instead of a raw <input>; ${add("input")}. Only type="hidden" stays native.`,
  },
  {
    selector: inputOfType(ANY_INPUT, DATE_TYPES),
    message: `Use a shadcn DatePicker (Calendar in a Popover) instead of a native date or time box; ${add("calendar popover")}. For a time, use Select.`,
  },
  {
    selector: inputOfType(ANY_INPUT, "checkbox"),
    message: `Use the shadcn Checkbox or Switch instead of a native checkbox; ${add("checkbox")} (or \`switch\`).`,
  },
  {
    selector: inputOfType(ANY_INPUT, "radio"),
    message: `Use the shadcn RadioGroup instead of a native radio; ${add("radio-group")}.`,
  },
  {
    selector: inputOfType('"input"', "file"),
    message: `Use a file field built on the shadcn Attachment instead of a raw file input; ${add("attachment input")}.`,
  },
  {
    selector: 'JSXOpeningElement[name.name="select"]',
    message: `Use the shadcn Select instead of <select>; ${add("select")}. For a long list, use a Combobox (Command in a Popover).`,
  },
  {
    selector: 'JSXOpeningElement[name.name="textarea"]',
    message: `Use the shadcn Textarea instead of <textarea>; ${add("textarea")}.`,
  },
  {
    selector: 'JSXOpeningElement[name.name="details"]',
    message: `Use the shadcn Collapsible or Accordion instead of <details>; ${add("collapsible")} (or \`accordion\`).`,
  },
  {
    selector: 'JSXOpeningElement[name.name="datalist"]',
    message: `Use a shadcn Combobox (Command in a Popover) instead of <datalist>; ${add("command popover")}.`,
  },
];

const NATIVE_SELECT = `Never use shadcn's native-select. Use the shadcn Select; ${add("select")}.`;

// no-restricted-imports covers imports and re-exports, but not import().
const nativeSelectImport = {
  selector: "ImportExpression[source.value=/(^|\\u002F)native-select$/]",
  message: NATIVE_SELECT,
};

const SHARED_FORMATTER =
  "Use formatDate, formatTime, formatDateTime, or formatRelative from @/lib/format/date, so the server and the browser render the same text.";

const dateFormatting = [
  {
    selector: "MemberExpression[property.name=/^toLocale(Date|Time)String$/]",
    message: SHARED_FORMATTER,
  },
  {
    selector: 'MemberExpression[property.name="toLocaleString"]',
    message: `${SHARED_FORMATTER} For a number, use Intl.NumberFormat with env.NEXT_PUBLIC_APP_LOCALE.`,
  },
  {
    selector: 'MemberExpression[object.name="Intl"][property.name="DateTimeFormat"]',
    message: SHARED_FORMATTER,
  },
];

const SOURCES = "{js,jsx,mjs,ts,tsx}";

const uiRules = [
  {
    name: "ui-rules",
    files: [`src/**/*.${SOURCES}`],
    ignores: ["src/components/ui/**"],
    rules: {
      "no-restricted-imports": [
        "error",
        { patterns: [{ group: ["**/native-select"], message: NATIVE_SELECT }] },
      ],
      "no-restricted-syntax": ["error", ...nativeControls, nativeSelectImport, ...dateFormatting],
    },
  },
  {
    name: "ui-rules/shared-date-formatter",
    files: [`src/lib/format/{date,date-settings}.${SOURCES}`],
    rules: {
      "no-restricted-syntax": ["error", ...nativeControls, nativeSelectImport],
    },
  },
];

export default uiRules;
