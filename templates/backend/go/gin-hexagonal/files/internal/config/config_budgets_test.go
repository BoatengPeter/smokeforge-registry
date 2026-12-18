package config

import (
	"testing"
	"time"
)

func TestConfigRejectsMisorderedBudgets(t *testing.T) {
	t.Parallel()

	tests := []struct {
		name    string
		mutate  func(*Config)
		wantErr bool
	}{
		{name: "ordered", mutate: func(*Config) {}},
		{name: "request equals write", mutate: func(c *Config) { c.RequestTimeout = c.WriteTimeout }, wantErr: true},
		{name: "long equals write", mutate: func(c *Config) { c.LongRequestTimeout = c.WriteTimeout }, wantErr: true},
		{name: "long below request", mutate: func(c *Config) { c.LongRequestTimeout = c.RequestTimeout - time.Second }, wantErr: true},
		{name: "upload cap below default", mutate: func(c *Config) { c.MaxUploadBytes = c.MaxBodyBytes - 1 }, wantErr: true},
	}

	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			t.Parallel()

			config := validConfig()
			config.RequestTimeout = 15 * time.Second
			config.LongRequestTimeout = 25 * time.Second
			config.WriteTimeout = 30 * time.Second
			config.MaxUploadBytes = 10 * config.MaxBodyBytes
			test.mutate(&config)

			if err := config.Validate(); (err != nil) != test.wantErr {
				t.Fatalf("Validate() error = %v, wantErr %v", err, test.wantErr)
			}
		})
	}
}
