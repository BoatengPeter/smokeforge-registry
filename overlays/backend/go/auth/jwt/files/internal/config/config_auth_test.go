package config

import (
	"strings"
	"testing"
)

func TestConfigValidateJWTSecret(t *testing.T) {
	t.Parallel()

	tests := []struct {
		name    string
		env     string
		value   string
		wantErr bool
	}{
		{name: "public value in development", env: "development", value: publicExampleValue},
		{name: "public value in production", env: "production", value: publicExampleValue, wantErr: true},
		{name: "own value in production", env: "production", value: strings.Repeat("k", 32)},
		{name: "short value", env: "development", value: "short", wantErr: true},
	}

	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			t.Parallel()

			config := validConfig()
			config.AppEnv = test.env
			config.JWTSecret = test.value

			err := config.Validate()
			if (err != nil) != test.wantErr {
				t.Fatalf("Validate() = %v, want an error: %v", err, test.wantErr)
			}

			if err != nil && !strings.Contains(err.Error(), "JWT_SECRET") {
				t.Fatalf("Validate() = %v, want it to name the setting", err)
			}
		})
	}
}
