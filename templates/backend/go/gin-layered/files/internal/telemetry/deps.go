//go:build tools

// Package telemetry pins the OpenTelemetry SDK, OTLP/HTTP exporter, and Go
// runtime instrumentation versions that the observability feature uses. The
// tools build tag keeps them out of the binary: without the feature the API
// links only the OpenTelemetry API, which records nothing. With the versions
// pinned here, adding or removing the feature never edits go.mod.
package telemetry

import (
	_ "go.opentelemetry.io/contrib/instrumentation/runtime"
	_ "go.opentelemetry.io/otel/exporters/otlp/otlpmetric/otlpmetrichttp"
	_ "go.opentelemetry.io/otel/exporters/otlp/otlptrace/otlptracehttp"
)
