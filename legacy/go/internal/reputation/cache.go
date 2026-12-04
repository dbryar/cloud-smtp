package reputation

import (
	"sync"
	"sync/atomic"
	"time"
)

// ReputationCache is a simple TTL-aware cache backed by sync.Map.
// It is safe for concurrent use.
type ReputationCache struct {
	data    sync.Map
	maxSize int
	ttl     time.Duration
	size    atomic.Int64
}

type cacheEntry struct {
	score     float64
	expiresAt time.Time
}

// NewCache returns a new ReputationCache with the given maximum size and TTL.
func NewCache(maxSize int, ttl time.Duration) *ReputationCache {
	return &ReputationCache{
		maxSize: maxSize,
		ttl:     ttl,
	}
}

// Get retrieves a score from the cache. It returns the score and true if the
// entry exists and has not expired. Expired entries are lazily deleted.
func (c *ReputationCache) Get(key string) (float64, bool) {
	val, ok := c.data.Load(key)
	if !ok {
		return 0, false
	}
	entry := val.(cacheEntry)
	if time.Now().After(entry.expiresAt) {
		c.data.Delete(key)
		c.size.Add(-1)
		return 0, false
	}
	return entry.score, true
}

// Set stores a score in the cache. If the cache is at capacity, the write is
// silently dropped (LRU eviction is approximated by TTL expiry).
func (c *ReputationCache) Set(key string, score float64) {
	// If already present, overwrite without changing size.
	if _, loaded := c.data.Load(key); loaded {
		c.data.Store(key, cacheEntry{
			score:     score,
			expiresAt: time.Now().Add(c.ttl),
		})
		return
	}
	// Check capacity before adding a new entry.
	if c.size.Load() >= int64(c.maxSize) {
		return
	}
	c.data.Store(key, cacheEntry{
		score:     score,
		expiresAt: time.Now().Add(c.ttl),
	})
	c.size.Add(1)
}

// Delete removes an entry from the cache.
func (c *ReputationCache) Delete(key string) {
	if _, loaded := c.data.LoadAndDelete(key); loaded {
		c.size.Add(-1)
	}
}

// Flush removes all entries from the cache.
func (c *ReputationCache) Flush() {
	c.data.Range(func(key, _ any) bool {
		c.data.Delete(key)
		return true
	})
	c.size.Store(0)
}
