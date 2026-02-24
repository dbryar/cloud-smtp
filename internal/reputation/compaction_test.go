package reputation

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"testing"
	"time"

	"github.com/dbryar/cloud-smtp/internal/dbadapter"
)

// mockCompactionStore implements CompactionStore for testing.
type mockCompactionStore struct {
	compositeRows []dbadapter.StaleScoreRow
	senderRows    []dbadapter.StaleScoreRow
	domainRows    []dbadapter.StaleScoreRow
	ipRows        []dbadapter.StaleScoreRow

	// Track calls for assertions.
	updated []updateCall
	deleted []deleteCall

	// callCount tracks how many times each list function has been called,
	// used to simulate batch exhaustion.
	compositeCallCount int
	senderCallCount    int
	domainCallCount    int
	ipCallCount        int
}

type updateCall struct {
	table string
	key   string
	score float64
}

type deleteCall struct {
	table string
	key   string
}

func (m *mockCompactionStore) ListStaleCompositeScores(_ context.Context, _ time.Time, _ int) ([]dbadapter.StaleScoreRow, error) {
	m.compositeCallCount++
	if m.compositeCallCount == 1 {
		return m.compositeRows, nil
	}
	return nil, nil
}

func (m *mockCompactionStore) ListStaleSenderScores(_ context.Context, _ time.Time, _ int) ([]dbadapter.StaleScoreRow, error) {
	m.senderCallCount++
	if m.senderCallCount == 1 {
		return m.senderRows, nil
	}
	return nil, nil
}

func (m *mockCompactionStore) ListStaleDomainScores(_ context.Context, _ time.Time, _ int) ([]dbadapter.StaleScoreRow, error) {
	m.domainCallCount++
	if m.domainCallCount == 1 {
		return m.domainRows, nil
	}
	return nil, nil
}

func (m *mockCompactionStore) ListStaleIPScores(_ context.Context, _ time.Time, _ int) ([]dbadapter.StaleScoreRow, error) {
	m.ipCallCount++
	if m.ipCallCount == 1 {
		return m.ipRows, nil
	}
	return nil, nil
}

func (m *mockCompactionStore) UpdateScoreValue(_ context.Context, table, key string, score float64) error {
	m.updated = append(m.updated, updateCall{table: table, key: key, score: score})
	return nil
}

func (m *mockCompactionStore) DeleteScore(_ context.Context, table, key string) error {
	m.deleted = append(m.deleted, deleteCall{table: table, key: key})
	return nil
}

func testLogger() *slog.Logger {
	return slog.New(slog.NewTextHandler(io.Discard, nil))
}

func TestCompactionJob(t *testing.T) {
	halfLife := 90 * 24 * time.Hour

	tests := []struct {
		name             string
		compositeRows    []dbadapter.StaleScoreRow
		senderRows       []dbadapter.StaleScoreRow
		domainRows       []dbadapter.StaleScoreRow
		ipRows           []dbadapter.StaleScoreRow
		wantMaterialized int
		wantPruned       int
		wantUpdates      []updateCall
		wantDeletes      []deleteCall
	}{
		{
			name:             "empty tables return 0,0",
			wantMaterialized: 0,
			wantPruned:       0,
		},
		{
			name: "stale score near neutral gets pruned",
			senderRows: []dbadapter.StaleScoreRow{
				{
					Key:      "alice@example.com",
					Score:    50.2,
					LastSeen: time.Now().Add(-180 * 24 * time.Hour), // 180 days ago
				},
			},
			wantMaterialized: 0,
			wantPruned:       1,
			wantDeletes: []deleteCall{
				{table: "sender", key: "alice@example.com"},
			},
		},
		{
			name: "stale score far from neutral gets materialized",
			domainRows: []dbadapter.StaleScoreRow{
				{
					Key:      "example.com",
					Score:    90.0,
					LastSeen: time.Now().Add(-halfLife), // one half-life ago
				},
			},
			wantMaterialized: 1,
			wantPruned:       0,
			wantUpdates: []updateCall{
				{table: "domain", key: "example.com"},
			},
		},
		{
			name: "bad actor score stays pinned and is not pruned",
			compositeRows: []dbadapter.StaleScoreRow{
				{
					Key:      "mx.bad.com|spam.org",
					Score:    10.0,
					LastSeen: time.Now().Add(-365 * 24 * time.Hour), // 1 year ago
				},
			},
			// Score <= BadActorFloor (20): ApplyDecay returns 10.0.
			// |10 - 50| = 40 which is NOT < PruneEpsilon, so no prune.
			// effective == row.Score, so no materialize either.
			wantMaterialized: 0,
			wantPruned:       0,
		},
		{
			name: "IP score near neutral gets pruned but not materialized",
			ipRows: []dbadapter.StaleScoreRow{
				{
					Key:      "192.168.1.1",
					Score:    50.1,
					LastSeen: time.Now().Add(-180 * 24 * time.Hour),
				},
			},
			wantMaterialized: 0,
			wantPruned:       1,
			wantDeletes: []deleteCall{
				{table: "ip", key: "192.168.1.1"},
			},
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			store := &mockCompactionStore{
				compositeRows: tt.compositeRows,
				senderRows:    tt.senderRows,
				domainRows:    tt.domainRows,
				ipRows:        tt.ipRows,
			}

			cfg := DefaultCompactionConfig()
			cfg.DecayHalfLife = halfLife

			job := NewCompactionJob(store, cfg, testLogger())
			materialized, pruned, err := job.Run(context.Background())
			if err != nil {
				t.Fatalf("unexpected error: %v", err)
			}

			if materialized != tt.wantMaterialized {
				t.Errorf("materialized = %d, want %d", materialized, tt.wantMaterialized)
			}
			if pruned != tt.wantPruned {
				t.Errorf("pruned = %d, want %d", pruned, tt.wantPruned)
			}

			if tt.wantDeletes != nil {
				if len(store.deleted) != len(tt.wantDeletes) {
					t.Fatalf("deletes: got %d, want %d", len(store.deleted), len(tt.wantDeletes))
				}
				for i, want := range tt.wantDeletes {
					got := store.deleted[i]
					if got.table != want.table || got.key != want.key {
						t.Errorf("delete[%d] = {%s, %s}, want {%s, %s}",
							i, got.table, got.key, want.table, want.key)
					}
				}
			}

			if tt.wantUpdates != nil {
				if len(store.updated) != len(tt.wantUpdates) {
					t.Fatalf("updates: got %d, want %d", len(store.updated), len(tt.wantUpdates))
				}
				for i, want := range tt.wantUpdates {
					got := store.updated[i]
					if got.table != want.table || got.key != want.key {
						t.Errorf("update[%d] = {%s, %s}, want {%s, %s}",
							i, got.table, got.key, want.table, want.key)
					}
				}
			}
		})
	}
}

// multiBatchStore returns rows in multiple batches to verify the loop continues.
type multiBatchStore struct {
	mockCompactionStore
	batchSize   int
	totalRows   []dbadapter.StaleScoreRow
	senderCalls int
}

func (m *multiBatchStore) ListStaleSenderScores(_ context.Context, _ time.Time, limit int) ([]dbadapter.StaleScoreRow, error) {
	m.senderCalls++
	start := (m.senderCalls - 1) * limit
	if start >= len(m.totalRows) {
		return nil, nil
	}
	end := start + limit
	if end > len(m.totalRows) {
		end = len(m.totalRows)
	}
	return m.totalRows[start:end], nil
}

func TestCompactionMultipleBatches(t *testing.T) {
	// Create 5 rows that will all be materialized, with batch size 2.
	// This means 3 batches: [2], [2], [1].
	halfLife := 90 * 24 * time.Hour
	rows := make([]dbadapter.StaleScoreRow, 5)
	for i := range rows {
		rows[i] = dbadapter.StaleScoreRow{
			Key:      fmt.Sprintf("user%d@example.com", i),
			Score:    80.0,
			LastSeen: time.Now().Add(-halfLife), // one half-life: effective ~65
		}
	}

	store := &multiBatchStore{
		totalRows: rows,
	}

	cfg := DefaultCompactionConfig()
	cfg.BatchSize = 2
	cfg.DecayHalfLife = halfLife

	job := NewCompactionJob(store, cfg, testLogger())
	materialized, pruned, err := job.Run(context.Background())
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}

	if materialized != 5 {
		t.Errorf("materialized = %d, want 5", materialized)
	}
	if pruned != 0 {
		t.Errorf("pruned = %d, want 0", pruned)
	}
	// Should have been called 4 times for sender: 3 batches + 1 empty.
	// But composite, domain, ip each get 1 call (returning empty from embedded mock).
	// 3 calls: batch of 2, batch of 2, batch of 1 (< batchSize, stops).
	if store.senderCalls != 3 {
		t.Errorf("senderCalls = %d, want 3", store.senderCalls)
	}
}

func TestCompactionContextCancellation(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	cancel() // cancel immediately

	store := &mockCompactionStore{
		senderRows: []dbadapter.StaleScoreRow{
			{Key: "alice@example.com", Score: 80.0, LastSeen: time.Now().Add(-180 * 24 * time.Hour)},
		},
	}

	cfg := DefaultCompactionConfig()
	job := NewCompactionJob(store, cfg, testLogger())

	_, _, err := job.Run(ctx)
	if err == nil {
		t.Fatal("expected context cancellation error, got nil")
	}
	if err != context.Canceled {
		t.Errorf("expected context.Canceled, got %v", err)
	}

	// No mutations should have happened.
	if len(store.updated) != 0 {
		t.Errorf("expected 0 updates, got %d", len(store.updated))
	}
	if len(store.deleted) != 0 {
		t.Errorf("expected 0 deletes, got %d", len(store.deleted))
	}
}
