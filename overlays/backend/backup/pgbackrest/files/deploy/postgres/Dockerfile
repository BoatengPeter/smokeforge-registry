# syntax=docker/dockerfile:1.7
# PostgreSQL 17 on Alpine with pgBackRest for continuous archiving and point-in-time
# recovery.
#
# Any Alpine-based PostgreSQL 17 image works; set POSTGRES_IMAGE in .env. Debian and
# Ubuntu do not: pgBackRest comes from Alpine's packages, and text indexes built under
# their glibc sort differently from Alpine's musl. Never mount a data directory of the
# other family here; move with a dump and restore
# (docs/runbooks/postgres-backup-and-restore.md).

ARG POSTGRES_IMAGE=postgres:17-alpine3.25

FROM ${POSTGRES_IMAGE}

# The version Alpine 3.25 packages. Each Alpine release has one, so change this together
# with the Alpine release of POSTGRES_IMAGE; the build stops when they do not match. See
# "Moving to a new Alpine release" in docs/runbooks/postgres-backup-and-restore.md.
# =~ also accepts Alpine's rebuilds of the same version (-r1, -r2).
ARG PGBACKREST_VERSION=2.60.1

# The package depends on Alpine's own PostgreSQL. Naming version 17 keeps another major
# version out; the server that runs is still the image's, first on the PATH.
ARG POSTGRES_IMAGE
RUN if [ ! -f /etc/alpine-release ]; then \
      echo "pgBackRest cannot be installed on ${POSTGRES_IMAGE}: POSTGRES_IMAGE must be Alpine-based. For Debian or Ubuntu use backup:wal-g. See docs/runbooks/postgres-backup-and-restore.md." >&2; \
      exit 1; \
    fi; \
    apk add --no-cache "pgbackrest=~${PGBACKREST_VERSION}" postgresql17 || { \
      echo "Alpine $(cat /etc/alpine-release), the base of ${POSTGRES_IMAGE}, has no pgBackRest ${PGBACKREST_VERSION}, or its package server did not answer. Set PGBACKREST_VERSION in the Dockerfile to the version this Alpine release packages." >&2; \
      exit 1; \
    }; \
    pgbackrest version
