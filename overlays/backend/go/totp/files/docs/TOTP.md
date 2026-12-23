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
