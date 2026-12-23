# Before you go live

## 1. Behind a load balancer or proxy: set `TRUSTED_PROXIES`

> **Do not skip this.** If anything sits between visitors and this API (a load
> balancer, nginx, Caddy, Traefik, Cloudflare, or a Next.js server) and
> `TRUSTED_PROXIES` is empty, the API sees one address for everybody. All
> signed-out visitors then share **one** rate limit. One busy visitor, or one
> attacker, can block sign-in for everyone.

The API logs this warning once when it detects the problem:

```text
requests arrive through a proxy but TRUSTED_PROXIES is not set
```

Set it to the addresses the **proxy connects from**, as IPs or CIDR ranges:

| In front of the API | `TRUSTED_PROXIES` |
| --- | --- |
| nginx or Caddy on the same machine | `127.0.0.1,::1` |
| A proxy or web app in the same Docker network | That network's subnet, from `docker network inspect <network>` |
| AWS ALB | The CIDR ranges of the load balancer's subnets |
| Cloudflare, then your proxy | Your proxy's address **and** Cloudflare's published ranges |

Rules:

- List every hop between the visitor and the API. The nearest address that is
  not listed is taken as the visitor.
- **Never use `0.0.0.0/0` or `::/0`.** Anyone could then claim any address and
  avoid the limits.
- Make the API reachable only through the proxy. Otherwise a caller inside a
  trusted range can invent addresses.
- The proxy must add `X-Forwarded-For`. nginx needs
  `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;`. Caddy, Traefik,
  and ALB do it by default.

Check it from two different networks, for example a laptop and a phone off
Wi-Fi:

```bash
curl -s -o /dev/null -D - https://api.example.com/api/v1/ping | grep -i ratelimit-remaining
```

Each network should count down from its own full allowance, and the request log shows the visitor's address as `client_ip`.

## 2. Order the timeouts

The proxy's timeout must be longer than `WRITE_TIMEOUT`, or visitors get a
dropped connection instead of a clear error. [API.md](API.md) lists every limit.

## 3. Share limits between instances

Limits are counted per process. With more than one instance, select the
`cache:redis` feature so they share one count.

## 4. Secrets and environment

- Set `APP_ENV=production`, and take secrets from the platform, never from a
  committed file.
- Run migrations before the new version starts. Any number of instances may run
  them at once.

## 5. Backups

If you host PostgreSQL yourself, select a backup feature before the first real user,
and follow `docs/runbooks/postgres-backup-and-restore.md`. The image decides which:
`backup:wal-g` for Debian or Ubuntu (glibc), `backup:pgbackrest` for Alpine (musl). A
database stays with the C library it was created under; only a dump and restore moves it.

> **Save the backup encryption key (`WALG_LIBSODIUM_KEY` or
> `PGBACKREST_REPO1_CIPHER_PASS`) in two places off the server.** Without it every backup is permanently unreadable.

Its alerts tell you when archiving stops: connect them as the runbook describes.
Then restore one backup to prove it works. A managed database needs its automatic
backups turned on.
