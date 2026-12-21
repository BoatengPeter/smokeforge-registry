package telemetry

import (
	"context"
	"errors"
	"net"
	"net/url"
	"strconv"

	"go.opentelemetry.io/otel/attribute"
	"go.opentelemetry.io/otel/codes"
	"go.opentelemetry.io/otel/trace"
	"go.opentelemetry.io/otel/trace/noop"
)

// StartClient starts a client span for a call to a dependency. It is a child of
// the span in ctx. Without one the call belongs to no request or job (a startup
// check, a health check, a lease renewal), and it gets no span: each would be a
// trace of its own.
func StartClient(
	ctx context.Context,
	tracer trace.Tracer,
	name string,
	attributes ...attribute.KeyValue,
) (context.Context, trace.Span) {
	if !trace.SpanContextFromContext(ctx).IsValid() {
		return ctx, noop.Span{}
	}

	return tracer.Start(ctx, name, trace.WithSpanKind(trace.SpanKindClient), trace.WithAttributes(attributes...))
}

// Fail marks span as failed with a low-cardinality error.type. The error
// message is left out on purpose: it can hold data, and log redaction does not
// apply to spans.
func Fail(span trace.Span, errorType string) {
	span.SetAttributes(attribute.String("error.type", errorType))
	span.SetStatus(codes.Error, "")
}

// ErrorType is the error.type of a failure that carries no code of its own:
// timeout, canceled, or _OTHER.
func ErrorType(err error) string {
	var netErr net.Error

	switch {
	case errors.Is(err, context.Canceled):
		return "canceled"
	case errors.Is(err, context.DeadlineExceeded), errors.As(err, &netErr) && netErr.Timeout():
		return "timeout"
	default:
		return "_OTHER"
	}
}

// ServerPort is the server.port of a URL: its port, or its scheme's default.
// It is 0 when neither is known.
func ServerPort(target *url.URL) int {
	if port, err := strconv.Atoi(target.Port()); err == nil {
		return port
	}

	switch target.Scheme {
	case "http":
		return 80
	case "https":
		return 443
	default:
		return 0
	}
}
