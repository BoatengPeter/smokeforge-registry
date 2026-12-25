import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

import uiRules from "./lint/ui-rules.mjs";

export default tseslint.config(
  { ignores: ["out", "dist", "node_modules", "coverage", "playwright-report", "test-results", "scripts", "src/renderer/src/components/ui/**", "src/renderer/src/hooks/use-mobile.ts"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ["src/**/*.{ts,tsx}", "tests/**/*.{ts,tsx}"],
    plugins: { "react-hooks": reactHooks },
    rules: {
      ...reactHooks.configs.recommended.rules,
      "@typescript-eslint/no-explicit-any": "off",
    },
  },
  // No native controls and one date formatter; see "UI components" in CONTEXT.md.
  ...uiRules,
);
