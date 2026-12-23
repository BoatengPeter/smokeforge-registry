-- +goose Up
-- Login challenges that a code was already checked for. Each is good for one.
CREATE TABLE IF NOT EXISTS totp_used_challenges (
    id uuid PRIMARY KEY,
    expires_at timestamptz NOT NULL
);

CREATE INDEX IF NOT EXISTS totp_used_challenges_expires_at_idx
    ON totp_used_challenges (expires_at);

-- +goose Down
DROP TABLE IF EXISTS totp_used_challenges;
