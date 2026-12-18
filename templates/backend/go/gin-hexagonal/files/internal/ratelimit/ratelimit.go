// Package ratelimit implements request limits with the generic cell rate
// algorithm (GCRA) over a replaceable store.
package ratelimit

import (
	"context"
	"errors"
	"hash/maphash"
	"sync"
	"time"
)

const (
	shardCount       = 64
	maxShardEntries  = 1024
	evictionsPerTake = 4
	breakerThreshold = 5
	breakerCooldown  = 10 * time.Second
)

// ErrStoreUnavailable means the breaker is open and the store was not called.
var ErrStoreUnavailable = errors.New("rate limit store unavailable")

// Policy is one named limit: Rate requests per second with bursts up to Burst.
type Policy struct {
	Name  string
	Rate  float64
	Burst int
}

// Enabled reports whether the policy limits anything.
func (p Policy) Enabled() bool {
	return p.Rate > 0 && p.Burst > 0
}

// Interval is the time one request takes to be replenished.
func (p Policy) Interval() time.Duration {
	return time.Duration(float64(time.Second) / p.Rate)
}

// Decision is the state of a bucket after one request.
type Decision struct {
	Allowed    bool
	Limit      int
	Remaining  int
	RetryAfter time.Duration
	ResetAfter time.Duration
}

// Store takes one request from the bucket identified by key.
type Store interface {
	Take(ctx context.Context, key string, policy Policy) (Decision, error)
}

type shard struct {
	mu      sync.Mutex
	entries map[string]time.Time
}

// Memory is a bounded in-process store for a single instance.
type Memory struct {
	seed   maphash.Seed
	now    func() time.Time
	shards [shardCount]shard
}

// NewMemory returns an empty in-process store.
func NewMemory() *Memory {
	store := &Memory{seed: maphash.MakeSeed(), now: time.Now}
	for index := range store.shards {
		store.shards[index].entries = make(map[string]time.Time)
	}

	return store
}

// Take implements Store. It never returns an error.
func (m *Memory) Take(_ context.Context, key string, policy Policy) (Decision, error) {
	now := m.now()
	bucket := &m.shards[maphash.String(m.seed, key)%shardCount]

	bucket.mu.Lock()
	defer bucket.mu.Unlock()

	bucket.evict(now, key)

	interval := policy.Interval()
	window := interval * time.Duration(policy.Burst)

	full := bucket.entries[key]
	if full.Before(now) {
		full = now
	}

	next := full.Add(interval)
	if wait := next.Add(-window).Sub(now); wait > 0 {
		return Decision{Limit: policy.Burst, RetryAfter: wait, ResetAfter: full.Sub(now)}, nil
	}

	bucket.entries[key] = next

	return Decision{
		Allowed:    true,
		Limit:      policy.Burst,
		Remaining:  int((window - next.Sub(now)) / interval),
		ResetAfter: next.Sub(now),
	}, nil
}

// evict drops a few refilled buckets per call, so no request pays for a full
// scan, and makes room when the shard is at its cap.
func (s *shard) evict(now time.Time, key string) {
	checked := 0

	for candidate, full := range s.entries {
		if checked == evictionsPerTake {
			break
		}

		checked++

		if !full.After(now) {
			delete(s.entries, candidate)
		}
	}

	if _, exists := s.entries[key]; exists || len(s.entries) < maxShardEntries {
		return
	}

	for candidate := range s.entries {
		delete(s.entries, candidate)

		return
	}
}

func (m *Memory) size() int {
	total := 0

	for index := range m.shards {
		m.shards[index].mu.Lock()
		total += len(m.shards[index].entries)
		m.shards[index].mu.Unlock()
	}

	return total
}

// Breaker stops calling a failing store for a cooldown, so an outage does not
// add the store's timeout to every request.
type Breaker struct {
	store     Store
	now       func() time.Time
	mu        sync.Mutex
	failures  int
	openUntil time.Time
}

// NewBreaker wraps store with a circuit breaker.
func NewBreaker(store Store) *Breaker {
	return &Breaker{store: store, now: time.Now}
}

// Take implements Store.
func (b *Breaker) Take(ctx context.Context, key string, policy Policy) (Decision, error) {
	if !b.admit() {
		return Decision{}, ErrStoreUnavailable
	}

	decision, err := b.store.Take(ctx, key, policy)

	// A client that went away says nothing about the store's health.
	if err != nil && errors.Is(ctx.Err(), context.Canceled) {
		return decision, err
	}

	b.record(err)

	return decision, err
}

// admit lets a single probe through once the cooldown has passed.
func (b *Breaker) admit() bool {
	b.mu.Lock()
	defer b.mu.Unlock()

	if b.failures < breakerThreshold {
		return true
	}

	now := b.now()
	if now.Before(b.openUntil) {
		return false
	}

	b.openUntil = now.Add(breakerCooldown)

	return true
}

func (b *Breaker) record(err error) {
	b.mu.Lock()
	defer b.mu.Unlock()

	if err == nil {
		b.failures = 0

		return
	}

	b.failures++
	b.openUntil = b.now().Add(breakerCooldown)
}
