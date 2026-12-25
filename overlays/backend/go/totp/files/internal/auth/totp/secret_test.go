package totp

import (
	"strings"
	"testing"

	"github.com/google/uuid"
)

const (
	testKey  = "0123456789abcdef0123456789abcdef"
	testSeed = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
)

func TestSecretCipher(t *testing.T) {
	t.Parallel()

	box := newTestCipher(t, testKey)
	userID := uuid.New()
	stored := box.encrypt(userID, testSeed)

	if !strings.HasPrefix(stored, "enc:v1:") || strings.Contains(stored, testSeed) {
		t.Fatalf("stored = %q, want it encrypted", stored)
	}

	if again := box.encrypt(userID, testSeed); again == stored {
		t.Fatal("two encryptions are equal, want a new nonce each time")
	}

	got, err := box.decrypt(userID, stored)
	if err != nil || got != testSeed {
		t.Fatalf("decrypt() = %q, %v, want the secret", got, err)
	}

	// Rows from before encryption existed are readable until they are migrated.
	if got, err := box.decrypt(userID, testSeed); err != nil || got != testSeed {
		t.Fatalf("decrypt() of a readable secret = %q, %v, want it unchanged", got, err)
	}
}

func TestSecretCipherRefuses(t *testing.T) {
	t.Parallel()

	box := newTestCipher(t, testKey)
	userID := uuid.New()
	stored := box.encrypt(userID, testSeed)

	tests := []struct {
		name   string
		box    *secretCipher
		userID uuid.UUID
		stored string
	}{
		{name: "another key", box: newTestCipher(t, strings.Repeat("k", 32)), userID: userID, stored: stored},
		{name: "another user", box: box, userID: uuid.New(), stored: stored},
		{name: "a cut value", box: box, userID: userID, stored: stored[:len(stored)-8]},
		{name: "not base64", box: box, userID: userID, stored: "enc:v1:?"},
		{name: "nothing", box: box, userID: userID, stored: "enc:v1:"},
	}

	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			t.Parallel()

			if got, err := test.box.decrypt(test.userID, test.stored); err == nil {
				t.Fatalf("decrypt() = %q, want an error", got)
			}
		})
	}
}

func newTestCipher(t *testing.T, key string) *secretCipher {
	t.Helper()

	box, err := newSecretCipher(key)
	if err != nil {
		t.Fatalf("new cipher: %v", err)
	}

	return box
}
