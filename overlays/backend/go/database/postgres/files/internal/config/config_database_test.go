package config

import (
	"testing"
	"time"
)

func TestConfigRejectsStatementTimeoutBelowRequestBudget(t *testing.T) {
	t.Parallel()

	config := validConfig()
	config.DatabaseStatementTimeout = config.LongRequestTimeout - time.Second

	if err := config.Validate(); err == nil {
		t.Fatal("expected an error")
	}
}
