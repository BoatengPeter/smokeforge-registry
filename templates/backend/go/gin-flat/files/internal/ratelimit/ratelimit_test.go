package ratelimit

import (
	"context"
	"errors"
	"fmt"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

type failingStore struct{ calls atomic.Int64 }

func (s *failingStore) Take(context.Context, string, Policy) (Decision, error) {
	s.calls.Add(1)

	return Decision{}, errors.New("store down")
}

func TestMemoryFollowsConfiguredRate(t *testing.T) {
	t.Parallel()

	now := time.Unix(1_700_000_000, 0)
	store := NewMemory()
	store.now = func() time.Time { return now }
	policy := Policy{Name: "test", Rate: 20, Burst: 5}

	take := func() Decision {
		decision, err := store.Take(t.Context(), "client", policy)
		if err != nil {
			t.Fatalf("take: %v", err)
		}

		return decision
	}

	for want := 4; want >= 0; want-- {
		if got := take(); !got.Allowed || got.Remaining != want || got.Limit != 5 {
			t.Fatalf("decision = %+v, want %d remaining", got, want)
		}
	}

	if got := take(); got.Allowed || got.RetryAfter != 50*time.Millisecond || got.ResetAfter != 250*time.Millisecond {
		t.Fatalf("limited decision = %+v", got)
	}

	allowed := 0

	for range 1000 {
		now = now.Add(time.Millisecond)

		if take().Allowed {
			allowed++
		}
	}

	if allowed != 20 {
		t.Fatalf("allowed %d requests in one second, want 20", allowed)
	}
}

func TestMemoryIsBounded(t *testing.T) {
	t.Parallel()

	store := NewMemory()

	var group sync.WaitGroup
	for worker := range 4 {
		group.Go(func() {
			for index := range 30_000 {
				if _, err := store.Take(t.Context(), fmt.Sprintf("%d-%d", worker, index), Policy{Rate: 1, Burst: 1}); err != nil {
					t.Errorf("take: %v", err)
				}
			}
		})
	}

	group.Wait()

	if size := store.size(); size > shardCount*maxShardEntries {
		t.Fatalf("store holds %d entries", size)
	}
}

func TestBreakerStopsCallingFailedStore(t *testing.T) {
	t.Parallel()

	now := time.Unix(1_700_000_000, 0)
	store := &failingStore{}
	breaker := NewBreaker(store)
	breaker.now = func() time.Time { return now }

	for range 50 {
		if _, err := breaker.Take(t.Context(), "client", Policy{Rate: 1, Burst: 1}); err == nil {
			t.Fatal("expected an error")
		}
	}

	if got := store.calls.Load(); got != breakerThreshold {
		t.Fatalf("store called %d times, want %d", got, breakerThreshold)
	}

	now = now.Add(breakerCooldown)
	_, _ = breaker.Take(t.Context(), "client", Policy{Rate: 1, Burst: 1})

	if got := store.calls.Load(); got != breakerThreshold+1 {
		t.Fatalf("store called %d times after the cooldown", got)
	}
}
