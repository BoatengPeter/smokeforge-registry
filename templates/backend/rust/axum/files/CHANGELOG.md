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
  `env`, and `version`; console format only when `APP_ENV=development`.
- One `server started` line (address and enabled features) and one
  `server stopped` line.
- Every log line of a request carries `request_id`.

### Changed

- A malformed or oversized incoming `X-Request-ID` is replaced by a UUIDv7
  instead of being passed through.
- An invalid `LOG_LEVEL` fails startup with a config error. `LOG_LEVEL` is a
  level (`debug`, `info`, `warn`, `error`), not a filter directive.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
