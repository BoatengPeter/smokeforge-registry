# syntax=docker/dockerfile:1.7
# PostgreSQL 17 with WAL-G for continuous archiving and point-in-time recovery.
#
# Any glibc-based PostgreSQL 17 image works; set POSTGRES_IMAGE in .env. Alpine does
# not: WAL-G ships glibc binaries only, and text indexes built under Alpine's musl
# sort differently. Never mount an Alpine data directory here; move with a dump and
# restore (docs/runbooks/postgres-backup-and-restore.md).

ARG POSTGRES_IMAGE=postgres:17-bookworm
ARG WALG_VERSION=v3.0.10

FROM ${POSTGRES_IMAGE} AS base

# Each binary is pinned to the checksum published with the release. Change
# WALG_VERSION and both checksums together.
FROM base AS walg-amd64
ARG WALG_VERSION
ADD --checksum=sha256:ef16ca5fc079feab65c79cfdb75d80ce0d84622a3ab25b1fd2c8a3b9f1e0d9e5 --chmod=0755 \
    https://github.com/wal-g/wal-g/releases/download/${WALG_VERSION}/wal-g-pg-22.04-amd64 /usr/local/bin/wal-g

FROM base AS walg-arm64
ARG WALG_VERSION
ADD --checksum=sha256:b137200f2adef0787ac5b460d0c2be56be0284811bbb42f5f8819daa82058223 --chmod=0755 \
    https://github.com/wal-g/wal-g/releases/download/${WALG_VERSION}/wal-g-pg-22.04-aarch64 /usr/local/bin/wal-g

FROM walg-${TARGETARCH}

# Fails the build when the binary does not run on this base.
ARG POSTGRES_IMAGE
RUN wal-g --version || { \
      echo "wal-g does not run on ${POSTGRES_IMAGE}: POSTGRES_IMAGE must be glibc-based (Debian or Ubuntu), not Alpine. See docs/runbooks/postgres-backup-and-restore.md." >&2; \
      exit 1; \
    }
