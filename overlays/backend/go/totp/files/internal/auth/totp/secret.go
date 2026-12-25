package totp

import (
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"fmt"
	"strings"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5"
)

const (
	// encryptedPrefix marks an encrypted value and its format. Base32 has no colon,
	// so a readable secret never looks like one.
	encryptedPrefix = "enc:v1:"
	// keyContext keeps this key apart from other uses of the same setting.
	keyContext = "smokeforge totp secret v1"
)

// secretCipher encrypts the TOTP secrets in the database with AES-256-GCM. The key
// is derived from TOTP_ENCRYPTION_KEY. Each value is bound to its user, so a copy in
// another user's row cannot be read.
type secretCipher struct {
	aead cipher.AEAD
}

func newSecretCipher(key string) (*secretCipher, error) {
	derived := hmac.New(sha256.New, []byte(key))
	derived.Write([]byte(keyContext))

	block, err := aes.NewCipher(derived.Sum(nil))
	if err != nil {
		return nil, fmt.Errorf("create totp cipher: %w", err)
	}

	// It puts a new random nonce in front of every ciphertext.
	aead, err := cipher.NewGCMWithRandomNonce(block)
	if err != nil {
		return nil, fmt.Errorf("create totp cipher: %w", err)
	}

	return &secretCipher{aead: aead}, nil
}

func (c *secretCipher) encrypt(userID uuid.UUID, secret string) string {
	sealed := c.aead.Seal(nil, nil, []byte(secret), userID[:])

	return encryptedPrefix + base64.StdEncoding.EncodeToString(sealed)
}

// decrypt reads a stored secret. One from before encryption existed is returned as it
// is, until `make db-migrate` encrypts it.
func (c *secretCipher) decrypt(userID uuid.UUID, stored string) (string, error) {
	encoded, encrypted := strings.CutPrefix(stored, encryptedPrefix)
	if !encrypted {
		return stored, nil
	}

	sealed, err := base64.StdEncoding.DecodeString(encoded)
	if err != nil {
		return "", fmt.Errorf("decode totp secret: %w", err)
	}

	secret, err := c.aead.Open(nil, nil, sealed, userID[:])
	if err != nil {
		return "", fmt.Errorf("decrypt totp secret: %w", err)
	}

	return string(secret), nil
}

// EncryptStored encrypts the secrets that were stored before encryption existed, and
// returns how many. The migrate command runs it after the SQL migrations, which cannot
// see the key. It is safe to repeat, and to run on several instances at once.
func EncryptStored(ctx context.Context, databaseURL, key string) (int64, error) {
	conn, err := pgx.Connect(ctx, databaseURL)
	if err != nil {
		return 0, fmt.Errorf("connect: %w", err)
	}

	defer func() {
		_ = conn.Close(context.WithoutCancel(ctx))
	}()

	service, err := NewService(conn, key)
	if err != nil {
		return 0, err
	}

	return service.encryptStored(ctx)
}
