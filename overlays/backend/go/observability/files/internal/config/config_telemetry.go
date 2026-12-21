package config

import (
	"fmt"
	"net/url"
	"slices"
	"strings"
)

// otelSamplers are the OTEL_TRACES_SAMPLER values the API understands.
var otelSamplers = []string{
	"parentbased_traceidratio",
	"parentbased_always_on",
	"parentbased_always_off",
	"traceidratio",
	"always_on",
	"always_off",
}

// validateTelemetry rejects export settings the OTLP/HTTP exporters would
// misread. An empty endpoint is valid: export is off until one is set.
func (c Config) validateTelemetry() error {
	if c.OTelExporterEndpoint != "" {
		endpoint, err := url.Parse(c.OTelExporterEndpoint)
		if err != nil || (endpoint.Scheme != "http" && endpoint.Scheme != "https") || endpoint.Host == "" {
			return fmt.Errorf("OTEL_EXPORTER_OTLP_ENDPOINT %q must be an http or https URL", c.OTelExporterEndpoint)
		}
	}

	if c.OTelExporterProtocol != "http/protobuf" {
		return fmt.Errorf("OTEL_EXPORTER_OTLP_PROTOCOL %q must be http/protobuf", c.OTelExporterProtocol)
	}

	if !slices.Contains(otelSamplers, c.OTelTracesSampler) {
		return fmt.Errorf("OTEL_TRACES_SAMPLER %q must be one of %s", c.OTelTracesSampler, strings.Join(otelSamplers, ", "))
	}

	if c.OTelTracesSamplerArg < 0 || c.OTelTracesSamplerArg > 1 {
		return fmt.Errorf("OTEL_TRACES_SAMPLER_ARG %v must be between 0 and 1", c.OTelTracesSamplerArg)
	}

	return nil
}

// TelemetryServiceName is the service.name of exported telemetry:
// OTEL_SERVICE_NAME when set, otherwise SERVICE_NAME, which defaults to the
// project name. Logs carry the same name in their service field unless the two
// are set differently.
func (c Config) TelemetryServiceName() string {
	if name := strings.TrimSpace(c.OTelServiceName); name != "" {
		return name
	}

	return c.ServiceName
}
