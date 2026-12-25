# Changelog

What changed in this app, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Add an entry under **Unreleased** in the same change as the code. Write what a
user or operator notices, not which files moved. On release, rename Unreleased
to the version and date, and start a new one.

## [Unreleased]

### Added

- Project scaffolded with smokeforge.

### Changed

- A release build no longer falls back to `http://localhost:8080`. `SMOKEFORGE_API_MODE`
  and `SMOKEFORGE_API_URL` are built in, and with API mode on the build stops while the
  address is missing.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
