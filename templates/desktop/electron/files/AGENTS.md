# AGENTS.md — generated Electron desktop app

This project was scaffolded by smokeforge. Read [CONTEXT.md](CONTEXT.md) before
changing code and [DESIGN.md](DESIGN.md) before visual work.

## Stack

- Electron 45, React 19, TypeScript 5.9
- electron-vite, Vite, electron-builder
- React Router 8, Tailwind CSS 4, shadcn/ui, Zod, React Hook Form
- Drizzle ORM + drizzle-kit on better-sqlite3; electron-log/updater/window-state
- TanStack Query, Table, Virtual, Zustand; Recharts; i18next
- Vitest; Playwright Electron when selected

## Layout

```text
src/main/       trusted process: lifecycle, windows, security, IPC, features, storage
src/preload/    contextBridge API only
src/renderer/   sandboxed React application
src/shared/     IPC schemas, types, and constants shared by both sides
tests/          unit, IPC, and Playwright Electron tests
docs/           architecture, security, packaging
```

## Rules

- Never expose raw `ipcRenderer`, Node primitives, filesystem, or shell access to
  the renderer.
- Keep `contextIsolation`, `sandbox`, and `webSecurity` enabled; never enable
  `nodeIntegration`.
- Validate every IPC payload in main with Zod.
- Add UI primitives with the shadcn CLI, never by hand. Read
  `docs/LIBRARIES.md` before adding a dependency.
- Keep main-process services testable and free of unnecessary Electron imports.
- Use the shared result type for renderer/main calls.
- Use the palette in `src/renderer/src/styles/globals.css`; never add raw hex or
  named palette colors in components.
- Read and invoke the project-scoped skills before changing relevant code:

- `electron-best-practices`
- `zod`
- `react-router`
- `drizzle`
- `frontend-ui-engineering`
- `vercel-react-best-practices`
- `vercel-composition-patterns`
- `frontend-design`
- `tailwind-design-system`
- `web-design-guidelines`
- `animation-vocabulary`
- `zustand` when state is selected
- `loading-and-empty-states`

`skills-lock.json` records the sources and content hashes. Use
`npx skills add https://github.com/addyosmani/agent-skills --skill frontend-ui-engineering`
to refresh the component-engineering skill. Read it before writing renderer
components; keep feature files modular and avoid one-file screens that mix
routing, data, forms, and presentation.

## Skills to invoke first

Load this one before you start the work, not after it:

- Before building or reviewing any screen that fetches data (a list, table, dashboard,
  record, or search), invoke the `loading-and-empty-states` skill (Skill tool; without
  one, read `.agents/skills/loading-and-empty-states/SKILL.md`) and apply it: render all
  six states.

## UI rules

`make lint` enforces these in the renderer; [CONTEXT.md](CONTEXT.md#ui-components-shadcn-first)
has the details.

- No native interactive controls, except hidden inputs. That includes a raw
  `<button>`, `Input` with `type="date"`, and shadcn's `native-select`, which is never
  installed.
- For any control, look in `src/renderer/src/components/ui`, then search the shadcn
  registry (`pnpm dlx shadcn@latest search` and `view`) and add it with `shadcn add`.
  Compose your own only where shadcn has nothing.
- Restyle it to the project's design system: tokens, radii, focus rings, light and
  dark.
- The window never scrolls. A page has one vertical scroll area: the shell's content
  area, or each pane of a split view. Never nest another inside it. A long table keeps
  its header in view and renders only its visible rows.
- Format dates only with `@/lib/format/date`.

| Need | Component; add a missing one with `pnpm dlx shadcn@latest add` |
| --- | --- |
| Date or time | `calendar popover` (DatePicker), `select` for the time |
| Long list | `command popover` (Combobox); pick by name, never type an ID |
| Short list | `select` |
| File | `attachment input label` |
| Choices | `checkbox`, `radio-group`, `switch` |
| Disclosure | `collapsible`, `accordion` |
| Scrolling panel | `scroll-area` |

## Changelog, features, and deployment

Three files describe the project. Update them in the same change as the code,
before reporting completion:

- [FEATURES.md](FEATURES.md): the finished features, and where each one lives. Read
  it first to learn what already exists. Add a row only when a feature works and its
  tests pass, and delete the row of a feature you remove. Planned work goes
  elsewhere, such as the project's issues or roadmap.
- [CHANGELOG.md](CHANGELOG.md): what changed, under `[Unreleased]`.
- [DEPLOYMENT.md](DEPLOYMENT.md): what to do and check before going live. Update it
  whenever a change alters deployment: a setting, a secret, a service, a domain, a
  migration step, or anything else for whoever runs the app. Every item has a
  `Check:` line, and secrets are named, never written down.

Skip them only when nothing a user or operator would notice has changed, such
as a refactor or a formatting fix.

## Planning and engineering workflow

Matt Pocock's skills, pinned in `skills-lock.json`, cover how work is planned,
recorded and built:

- `setup-matt-pocock-skills`: run once to configure the issue tracker, triage
  labels and domain docs.
- `wayfinder`: plan work too big for one session as a map of decision tickets.
- `grill-with-docs`, `grilling`, `grill-me`: stress-test a plan.
  `grill-with-docs` and `domain-modeling` record terms in `GLOSSARY.md` and
  decisions as ADRs.
- `to-spec`, `to-tickets`, `triage`: turn a plan into a spec and tracer-bullet
  tickets, and move them through triage.
- `implement`, `tdd`, `code-review`, `codebase-design`, `pr`: build a ticket
  test-first, review it, and write the pull request.
- `prototype`, `research`: answer a design question with a throwaway prototype
  or a cited research note.
- `ask-matt`: which of these fits the situation.

`CONTEXT.md` holds this project's engineering rules, not a domain glossary;
the glossary is `GLOSSARY.md`. If `setup-matt-pocock-skills` offers to rename
it to `GLOSSARY`, decline.
