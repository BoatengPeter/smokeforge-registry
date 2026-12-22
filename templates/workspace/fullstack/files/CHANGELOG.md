# Changelog

What changed in this workspace, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

Add an entry under **Unreleased** in the same change as the code. Write what a
user or operator notices, not which files moved. On release, rename Unreleased
to the version and date, and start a new one.

## [Unreleased]

### Added

- Project scaffolded with smokeforge.
- With the `docker` and `observability` features, `make docker-up` also starts one
  local Grafana stack that receives the telemetry of the API and the web server.
  For development only.

<!-- Use these headings when they apply: Added, Changed, Deprecated, Removed, Fixed, Security. -->
