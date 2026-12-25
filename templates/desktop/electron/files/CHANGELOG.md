# Changelog

What changed in this app, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Add an entry under **Unreleased** in the same change as the code. Write what a
user or operator notices, not which files moved. On release, rename Unreleased
to the version and date, and start a new one.

## [Unreleased]

### Added

- Project scaffolded with smokeforge.
- `make lint` fails on native controls in the renderer (raw buttons, inputs, selects,
  textareas, checkboxes, radios, file and date boxes, `<details>`, `<datalist>`) and on
  shadcn's `native-select`. Each message names the shadcn component to use and its
  command.
- One date and time formatter, `src/renderer/src/lib/format/date.ts`.
  `VITE_APP_LOCALE` (default `en-US`) and `VITE_APP_TIME_ZONE` (default `UTC`) set its
  output. They are fixed at build time, and an invalid value stops the build and
  `make dev`.

### Changed

- Relative times on the Home, Library, and Activity pages come from the shared
  formatter: "now" and "2 hours ago" instead of "less than a minute ago" and "about 2
  hours ago".
- With the `auth:electron` feature: the sign-in form and the sign-out button use the
  shadcn/ui `Input`, `Label`, and `Button` in the app's colors, and the fields have
  visible labels.
- With the `storage:sqlite` feature: the Library's sort headers are shadcn/ui buttons
  with a hover state and a focus ring.
- A packaged app no longer falls back to `http://localhost:8080`. `DESKTOP_API_URL` is
  built in, also from `.env`, and `make package` stops while it is missing or points at
  this computer. `none` means the app uses no API.

### Removed

- The `date-fns` dependency. The shared formatter replaces it.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
