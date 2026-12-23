# Redis cache

`cache::Store` is the cache boundary. `cache::redis::RedisCache` implements it
with async `get`, `set`, `delete`, and `ping` methods.

- `cache::get_json` and `cache::set_json` encode typed JSON values.
- Keys must not be empty.
- Writes require an explicit positive TTL.
- The API starts without Redis. It waits at most `REDIS_TIMEOUT_SECONDS`, logs
  `cache unavailable; rate limits are in-process until it answers`, and keeps trying
  in the background, at first after one second and then up to ten seconds apart.
  When Redis answers it logs `cache available; rate limits are shared`. No restart is
  needed, and cache calls work from then on too. Cache usage stays opt-in per feature.
- API rate limits are shared between instances through one atomic script. If Redis
  fails after it was reachable, requests are allowed, and after five failures the
  limiter asks it again only every ten seconds.
- Every request that Redis did not decide counts in
  `http.server.rate_limit.store_errors`.
- `RedisCache::connect` fails when Redis is down; `RedisCache::lazy` connects on first
  use.
- Do not cache secrets or authorization decisions without a deliberate policy.

```bash
make cache-up
make cache-down
```

## Telemetry

With the `observability` feature these calls are traced. [OBSERVABILITY.md](OBSERVABILITY.md)
lists the spans, attributes, and metrics under "Redis".
