package errortracking

import (
	"testing"
)

func TestRequestFromContext(t *testing.T) {
	t.Parallel()

	request := Request{ID: "request-1", Method: "GET", Route: "/items/{id}"}

	if got := RequestFromContext(NewContext(t.Context(), request)); got != request {
		t.Errorf("RequestFromContext() = %+v, want %+v", got, request)
	}

	if got := RequestFromContext(t.Context()); got != (Request{}) {
		t.Errorf("RequestFromContext() outside a request = %+v, want a zero Request", got)
	}
}
