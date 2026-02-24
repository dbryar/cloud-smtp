package reputation

import (
	"testing"
	"time"
)

func TestCacheGetSet(t *testing.T) {
	c := NewCache(100, 1*time.Minute)

	// Miss on empty cache.
	if _, ok := c.Get("missing"); ok {
		t.Fatal("expected cache miss for unknown key")
	}

	// Set and get.
	c.Set("k1", 75.0)
	score, ok := c.Get("k1")
	if !ok {
		t.Fatal("expected cache hit for k1")
	}
	if score != 75.0 {
		t.Fatalf("expected 75.0, got %f", score)
	}
}

func TestCacheOverwrite(t *testing.T) {
	c := NewCache(100, 1*time.Minute)
	c.Set("k1", 60.0)
	c.Set("k1", 80.0)
	score, ok := c.Get("k1")
	if !ok || score != 80.0 {
		t.Fatalf("expected 80.0 after overwrite, got %f (ok=%v)", score, ok)
	}
}

func TestCacheDelete(t *testing.T) {
	c := NewCache(100, 1*time.Minute)
	c.Set("k1", 42.0)
	c.Delete("k1")
	if _, ok := c.Get("k1"); ok {
		t.Fatal("expected cache miss after delete")
	}
	// Delete non-existent key should not panic.
	c.Delete("nope")
}

func TestCacheTTLExpiry(t *testing.T) {
	c := NewCache(100, 1*time.Millisecond)
	c.Set("k1", 99.0)
	time.Sleep(5 * time.Millisecond)
	if _, ok := c.Get("k1"); ok {
		t.Fatal("expected cache miss after TTL expiry")
	}
}

func TestCacheMaxSize(t *testing.T) {
	c := NewCache(2, 1*time.Minute)
	c.Set("a", 1.0)
	c.Set("b", 2.0)
	c.Set("c", 3.0) // Should be silently dropped.

	if _, ok := c.Get("c"); ok {
		t.Fatal("expected cache miss for key exceeding max size")
	}
	// Existing keys should still be present.
	if _, ok := c.Get("a"); !ok {
		t.Fatal("expected cache hit for key a")
	}
	if _, ok := c.Get("b"); !ok {
		t.Fatal("expected cache hit for key b")
	}
}

func TestCacheMaxSizeAfterDelete(t *testing.T) {
	c := NewCache(2, 1*time.Minute)
	c.Set("a", 1.0)
	c.Set("b", 2.0)
	c.Delete("a")
	c.Set("c", 3.0) // Should succeed now.
	if _, ok := c.Get("c"); !ok {
		t.Fatal("expected cache hit for key c after freeing space")
	}
}
