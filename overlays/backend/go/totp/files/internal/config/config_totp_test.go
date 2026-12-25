package config

import (
	"strings"
	"testing"
)

func TestConfigValidateTOTPKey(t *testing.T) {
	t.Parallel()

	for env, value := range map[string]string{"production": publicExampleValue, "development": "short"} {
		config := validConfig()
		config.AppEnv = env
		config.TOTPEncryptionKey = value

		err := config.Validate()
		if err == nil || !strings.Contains(err.Error(), "TOTP_ENCRYPTION_KEY") {
			t.Errorf("Validate() with %q in %s = %v, want an error that names the setting", value, env, err)
		}
	}
}
