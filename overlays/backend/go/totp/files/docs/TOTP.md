# TOTP

The TOTP overlay adds a second factor to the JWT auth overlay.

## Flow

1. `GET /api/v1/auth/totp/status` checks whether TOTP is enabled.
2. `POST /api/v1/auth/totp/setup` returns a secret and `otpauth://` URL.
3. Add the secret to an authenticator app.
4. `POST /api/v1/auth/totp/enable` confirms a current code and returns ten
   one-time recovery codes.
5. Password login returns `202` with a short-lived challenge when TOTP is
   enabled. `POST /api/v1/auth/login/totp` completes the login.
6. `POST /api/v1/auth/totp/disable` requires a current TOTP or recovery code.

A challenge is good for **one checked code**, right or wrong. After a wrong code the
user signs in with the password again, and a second attempt with the same challenge
answers `401`. A code that is not 6 to 20 characters long (`422`) and a rate-limited
attempt (`429`) are refused before any check and leave the challenge usable. Used
challenges are kept in `totp_used_challenges`, so this holds across instances; each
login removes up to 100 records that expired more than an hour ago. When the record
cannot be written, no code is checked.

All TOTP routes except the login require a Bearer access token. Recovery codes are stored as
SHA-256 hashes and can be used once. Never log the secret, a code, or a recovery
code.

## Secrets in the database

`users.totp_secret` holds each secret encrypted with AES-256-GCM (`enc:v1:…`). The key comes
from `TOTP_ENCRYPTION_KEY`, at least 32 characters; the generator writes a random one to
`.env`. In production the API does not start with the public value of `.env.example`.

- **Keep a second copy of the key**, off the server and apart from the backups. Whoever
  has the key and a copy of the database can make valid codes. Without the key every
  code is refused with a `500`; only recovery codes still work.
- **Every process needs the same key**: the API, the workers, and `migrate`.
- **Changing the key** makes the stored secrets unreadable. There is no built-in
  rotation: users have to turn two-factor sign-in off with a recovery code and set it up
  again.

### A project that stored readable secrets

The `migrate up` command encrypts them after the SQL migrations. It needs the key, and running it again
changes nothing. The new API reads both forms.

1. Back up the database, and set `TOTP_ENCRYPTION_KEY`.
2. Stop the previous version of the API: it cannot read encrypted secrets, so
   two-factor sign-in would fail on it.
3. Run `make db-migrate`, then start the new version.
4. Older backups still hold readable secrets. Delete them when you no longer need them.

To go back to the previous version, restore that backup.
