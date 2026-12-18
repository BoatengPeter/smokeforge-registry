# Library sync API

The Rust backend exposes one versioned, user-scoped Library resource for desktop
offline sync.

- `GET /api/v1/library/snapshot`
- `GET /api/v1/library/changes?cursor=&limit=`
- `GET /api/v1/library/{id}`
- `POST /api/v1/library` with `Idempotency-Key`
- `PATCH /api/v1/library/{id}` with `If-Match` and `Idempotency-Key`
- `DELETE /api/v1/library/{id}` with `If-Match` and `Idempotency-Key`

The SQLx migration is `0005_library_sync.sql`. Versions increment on mutations;
stale versions return `409`. The change feed is append-only and includes
tombstones. Idempotency records are scoped per user and expire after 24 hours.

The key, the change, and the stored response commit in one PostgreSQL
transaction, so the guarantee does not depend on Redis. A failed, timed-out, or
crashed request leaves the key free to retry.

- A finished key replays its response with `Idempotent-Replayed: true`.
- `409 idempotency_in_progress`: the first request is still running. Retry the
  same request after `Retry-After`; it is not a version conflict.
- `422 idempotency_key_reused`: the key belongs to a different request.
