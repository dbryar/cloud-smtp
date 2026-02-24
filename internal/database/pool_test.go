package database

import (
	"context"
	"os"
	"testing"
	"time"
)

func TestNewPool(t *testing.T) {
	url := os.Getenv("DATABASE_URL")
	if url == "" {
		t.Skip("DATABASE_URL not set, skipping integration test")
	}

	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()

	pool, err := NewPool(ctx, PoolConfig{
		URL:      url,
		MaxConns: 2,
	})
	if err != nil {
		t.Fatal(err)
	}
	defer pool.Close()

	// Verify pool works
	var result int
	err = pool.QueryRow(ctx, "SELECT 1").Scan(&result)
	if err != nil {
		t.Fatal(err)
	}
	if result != 1 {
		t.Fatalf("result = %d", result)
	}
}

func TestNewPool_BadURL(t *testing.T) {
	ctx := context.Background()
	_, err := NewPool(ctx, PoolConfig{URL: "not-a-url"})
	if err == nil {
		t.Fatal("expected error for bad URL")
	}
}
