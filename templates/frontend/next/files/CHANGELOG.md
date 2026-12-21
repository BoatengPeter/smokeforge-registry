# Changelog

What changed in this app, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Add an entry under **Unreleased** in the same change as the code. Write what a
user or operator notices, not which files moved. On release, rename Unreleased
to the version and date, and start a new one.

## [Unreleased]

### Added

- Project scaffolded with smokeforge.
- Log baseline: JSON lines on stdout with `time`, `level`, `msg`, `service`,
  `env`, and `version`; readable lines only when `APP_ENV=development`.
- One `server started` line (address and enabled features) and one
  `server stopped` line.
- `X-Request-ID` on every response: a valid incoming ID is kept, anything else
  becomes a UUIDv7. Lines logged inside `withApi` carry `request_id`.

### Changed

- An invalid `LOG_LEVEL` or `APP_ENV` stops the server at startup.
  `LOG_LEVEL` accepts `debug`, `info`, `warn`, `error`, and `silent`.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
