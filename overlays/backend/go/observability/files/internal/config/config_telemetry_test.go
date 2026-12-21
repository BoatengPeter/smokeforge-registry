package config

import (
	"strings"
	"testing"
)

func TestConfigValidateTelemetry(t *testing.T) {
	t.Parallel()

	tests := []struct {
		name    string
		change  func(*Config)
		message string
	}{
		{name: "export off without an endpoint", change: func(*Config) {}},
		{name: "http endpoint", change: func(c *Config) { c.OTelExporterEndpoint = "http://localhost:4318" }},
		{name: "https endpoint with a path", change: func(c *Config) { c.OTelExporterEndpoint = "https://otlp.example.com/otlp" }},
		{name: "endpoint without a scheme", change: func(c *Config) { c.OTelExporterEndpoint = "localhost:4318" }, message: "OTEL_EXPORTER_OTLP_ENDPOINT"},
		{name: "grpc protocol", change: func(c *Config) { c.OTelExporterProtocol = "grpc" }, message: "OTEL_EXPORTER_OTLP_PROTOCOL"},
		{name: "unknown sampler", change: func(c *Config) { c.OTelTracesSampler = "jaeger_remote" }, message: "OTEL_TRACES_SAMPLER"},
		{name: "ratio above one", change: func(c *Config) { c.OTelTracesSamplerArg = 1.5 }, message: "OTEL_TRACES_SAMPLER_ARG"},
		{name: "negative ratio", change: func(c *Config) { c.OTelTracesSamplerArg = -0.1 }, message: "OTEL_TRACES_SAMPLER_ARG"},
	}

	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			t.Parallel()

			config := validConfig()
			test.change(&config)

			err := config.Validate()
			if test.message == "" && err != nil {
				t.Fatalf("Validate() = %v, want nil", err)
			}

			if test.message != "" && (err == nil || !strings.Contains(err.Error(), test.message)) {
				t.Fatalf("Validate() = %v, want an error naming %s", err, test.message)
			}
		})
	}
}

func TestConfigTelemetryServiceName(t *testing.T) {
	t.Parallel()

	config := validConfig()
	config.ServiceName = "orders"

	if got := config.TelemetryServiceName(); got != "orders" {
		t.Fatalf("TelemetryServiceName() = %q, want SERVICE_NAME", got)
	}

	config.OTelServiceName = "orders-api"

	if got := config.TelemetryServiceName(); got != "orders-api" {
		t.Fatalf("TelemetryServiceName() = %q, want OTEL_SERVICE_NAME", got)
	}
}
