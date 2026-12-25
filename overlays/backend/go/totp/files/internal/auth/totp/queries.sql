-- name: GetTOTPState :one
SELECT totp_secret, totp_enabled
FROM users
WHERE id = $1;

-- name: SetTOTPSecret :exec
UPDATE users
SET totp_secret = $2, totp_enabled = false, updated_at = now()
WHERE id = $1;

-- name: ListPlaintextTOTPSecrets :many
SELECT id, totp_secret
FROM users
WHERE totp_secret NOT LIKE 'enc:%'
ORDER BY id
LIMIT 500;

-- name: EncryptTOTPSecret :execrows
UPDATE users
SET totp_secret = sqlc.arg(encrypted)
WHERE id = sqlc.arg(id) AND totp_secret = sqlc.arg(plaintext);

-- name: EnableTOTP :exec
UPDATE users
SET totp_enabled = true, updated_at = now()
WHERE id = $1;

-- name: DisableTOTP :exec
UPDATE users
SET totp_secret = NULL, totp_enabled = false, updated_at = now()
WHERE id = $1;

-- name: DeleteRecoveryCodes :exec
DELETE FROM totp_recovery_codes
WHERE user_id = $1;

-- name: CreateRecoveryCode :exec
INSERT INTO totp_recovery_codes (id, user_id, code_hash)
VALUES ($1, $2, $3);

-- name: GetRecoveryCode :one
SELECT id
FROM totp_recovery_codes
WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL;

-- name: ConsumeRecoveryCode :execrows
UPDATE totp_recovery_codes
SET used_at = now()
WHERE id = $1 AND used_at IS NULL;

-- UseChallenge records nothing for a challenge that is already recorded.
-- Records stay for an hour after the challenge expires, in case the clocks of the
-- API and the database disagree. A concurrent request that removes the same
-- records is not waited for.
-- name: UseChallenge :execrows
WITH expired AS (
    DELETE FROM totp_used_challenges
    WHERE id IN (
        SELECT old.id
        FROM totp_used_challenges AS old
        WHERE old.expires_at < now() - interval '1 hour'
        ORDER BY old.expires_at
        LIMIT 100
        FOR UPDATE SKIP LOCKED
    )
)
INSERT INTO totp_used_challenges (id, expires_at)
VALUES ($1, $2)
ON CONFLICT (id) DO NOTHING;
