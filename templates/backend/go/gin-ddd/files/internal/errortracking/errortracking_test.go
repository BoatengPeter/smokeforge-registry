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

func TestJobFromContext(t *testing.T) {
	t.Parallel()

	job := Job{Type: "invoice.send", Attempt: 2}

	if got, ok := JobFromContext(NewJobContext(t.Context(), job)); !ok || got != job {
		t.Errorf("JobFromContext() = %+v, %t, want %+v", got, ok, job)
	}

	if got, ok := JobFromContext(t.Context()); ok {
		t.Errorf("JobFromContext() outside a job = %+v, want none", got)
	}
}
