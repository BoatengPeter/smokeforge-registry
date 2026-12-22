// Package errortracking is where the application hands over the failures nobody
// handled: recovered panics, and errors that end a request with a 500
// internal_error. The base only calls it; the error-tracking feature adds the
// client that sends them. Without the feature every call is a no-op.
package errortracking

import "context"

// Request identifies the HTTP request a failure belongs to. It holds nothing a
// caller controls beyond the validated request ID: no path, query, header, or
// body.
type Request struct {
	ID     string
	Method string
	// Route is the route pattern in the shared {name} form, empty when no route
	// matched.
	Route string
}

type contextKey struct{}

// report is set by the error-tracking feature.
var report func(ctx context.Context, value any, isPanic bool)

// NewContext returns a copy of ctx that carries request, so a failure reported
// with it names the request.
func NewContext(ctx context.Context, request Request) context.Context {
	return context.WithValue(ctx, contextKey{}, request)
}

// RequestFromContext returns the request stored by NewContext, or a zero Request
// when ctx does not belong to one.
func RequestFromContext(ctx context.Context) Request {
	request, _ := ctx.Value(contextKey{}).(Request)

	return request
}

// ReportPanic reports a recovered panic. Call it from the deferred function that
// recovered, so the report holds the stack of the panic.
func ReportPanic(ctx context.Context, recovered any) {
	if report != nil {
		report(ctx, recovered, true)
	}
}

// ReportError reports an unexpected error. Expected ones, such as a failed
// validation, are not failures of the application: do not report them.
func ReportError(ctx context.Context, err error) {
	if report != nil {
		report(ctx, err, false)
	}
}
