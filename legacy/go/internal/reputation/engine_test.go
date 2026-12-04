package reputation

import (
	"context"
	"testing"
	"time"

	"github.com/dbryar/cloud-smtp/internal/dbadapter"
)

// ---------------------------------------------------------------------------
// Mock ReputationStore
// ---------------------------------------------------------------------------

type mockStore struct {
	compositeScores map[string]*dbadapter.ScoreRecord // "mta|sender" -> record
	domainScores    map[string]*dbadapter.ScoreRecord
	senderScores    map[string]*dbadapter.ScoreRecord
}

func newMockStore() *mockStore {
	return &mockStore{
		compositeScores: make(map[string]*dbadapter.ScoreRecord),
		domainScores:    make(map[string]*dbadapter.ScoreRecord),
		senderScores:    make(map[string]*dbadapter.ScoreRecord),
	}
}

func (m *mockStore) GetCompositeScore(_ context.Context, mtaDomain, senderDomain string) (*dbadapter.ScoreRecord, error) {
	return m.compositeScores[mtaDomain+"|"+senderDomain], nil
}

func (m *mockStore) GetDomainScore(_ context.Context, domain string) (*dbadapter.ScoreRecord, error) {
	return m.domainScores[domain], nil
}

func (m *mockStore) GetSenderScore(_ context.Context, address string) (*dbadapter.ScoreRecord, error) {
	return m.senderScores[address], nil
}

func (m *mockStore) UpsertCompositeScore(_ context.Context, mtaDomain, senderDomain string, score float64) error {
	m.compositeScores[mtaDomain+"|"+senderDomain] = &dbadapter.ScoreRecord{
		Score:    score,
		LastSeen: time.Now(),
	}
	return nil
}

func (m *mockStore) UpsertDomainScore(_ context.Context, domain string, score float64) error {
	m.domainScores[domain] = &dbadapter.ScoreRecord{
		Score:    score,
		LastSeen: time.Now(),
	}
	return nil
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

func TestResolveScoreUnknownSender(t *testing.T) {
	store := newMockStore()
	eng := New(store, DefaultConfig())

	key := CompositeKey{MTAOrgDomain: "example.com", SenderDomain: "sender.com"}
	score, err := eng.ResolveScore(context.Background(), key)
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if score != Neutral {
		t.Errorf("expected neutral (%.1f) for unknown sender, got %.1f", Neutral, score)
	}
}

func TestResolveScoreFromDB(t *testing.T) {
	store := newMockStore()
	store.compositeScores["bigcorp.com|newsletter.com"] = &dbadapter.ScoreRecord{
		Score:    80.0,
		LastSeen: time.Now(), // recent — no decay
	}

	eng := New(store, DefaultConfig())
	key := CompositeKey{MTAOrgDomain: "bigcorp.com", SenderDomain: "newsletter.com"}

	score, err := eng.ResolveScore(context.Background(), key)
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if score < 79.9 || score > 80.1 {
		t.Errorf("expected ~80.0, got %.2f", score)
	}
}

func TestResolveScoreWithDecay(t *testing.T) {
	store := newMockStore()
	halfLife := 90 * 24 * time.Hour
	store.compositeScores["bigcorp.com|old.com"] = &dbadapter.ScoreRecord{
		Score:    90.0,
		LastSeen: time.Now().Add(-halfLife), // one half-life ago
	}

	cfg := DefaultConfig()
	cfg.DecayHalfLife = halfLife
	eng := New(store, cfg)
	key := CompositeKey{MTAOrgDomain: "bigcorp.com", SenderDomain: "old.com"}

	score, err := eng.ResolveScore(context.Background(), key)
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	// Expected: 50 + (90-50)*0.5 = 70
	if score < 69.5 || score > 70.5 {
		t.Errorf("expected ~70.0 after one half-life decay, got %.2f", score)
	}
}

func TestResolveScoreCacheHit(t *testing.T) {
	store := newMockStore()
	store.compositeScores["a.com|b.com"] = &dbadapter.ScoreRecord{
		Score:    75.0,
		LastSeen: time.Now(),
	}

	eng := New(store, DefaultConfig())
	key := CompositeKey{MTAOrgDomain: "a.com", SenderDomain: "b.com"}
	ctx := context.Background()

	// First call populates cache.
	s1, _ := eng.ResolveScore(ctx, key)

	// Change DB — cache should still return old value.
	store.compositeScores["a.com|b.com"].Score = 99.0
	s2, _ := eng.ResolveScore(ctx, key)

	if s1 != s2 {
		t.Errorf("expected cache hit to return same score: first=%f, second=%f", s1, s2)
	}
}

func TestResolveScoreFallbackToDomain(t *testing.T) {
	store := newMockStore()
	// No composite score, but domain score exists.
	store.domainScores["sender.com"] = &dbadapter.ScoreRecord{
		Score:    65.0,
		LastSeen: time.Now(),
	}

	eng := New(store, DefaultConfig())
	key := CompositeKey{MTAOrgDomain: "mta.com", SenderDomain: "sender.com"}

	score, err := eng.ResolveScore(context.Background(), key)
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if score < 64.9 || score > 65.1 {
		t.Errorf("expected ~65.0 from domain fallback, got %.2f", score)
	}
}

func TestUpdateScore(t *testing.T) {
	store := newMockStore()
	store.compositeScores["a.com|b.com"] = &dbadapter.ScoreRecord{
		Score:    50.0,
		LastSeen: time.Now(),
	}

	eng := New(store, DefaultConfig())
	key := CompositeKey{MTAOrgDomain: "a.com", SenderDomain: "b.com"}
	ctx := context.Background()

	// Apply positive delta.
	if err := eng.UpdateScore(ctx, key, 10.0); err != nil {
		t.Fatalf("unexpected error: %v", err)
	}

	// Score should be updated in DB.
	rec := store.compositeScores["a.com|b.com"]
	if rec == nil || rec.Score < 59.9 || rec.Score > 60.1 {
		t.Errorf("expected DB score ~60.0 after +10, got %v", rec)
	}

	// Cache should be invalidated, so next resolve reads from DB.
	score, _ := eng.ResolveScore(ctx, key)
	if score < 59.9 || score > 60.1 {
		t.Errorf("expected ~60.0 after update, got %.2f", score)
	}
}

func TestUpdateScoreClamp(t *testing.T) {
	store := newMockStore()
	store.compositeScores["a.com|b.com"] = &dbadapter.ScoreRecord{
		Score:    95.0,
		LastSeen: time.Now(),
	}

	eng := New(store, DefaultConfig())
	key := CompositeKey{MTAOrgDomain: "a.com", SenderDomain: "b.com"}
	ctx := context.Background()

	// Push above 100.
	if err := eng.UpdateScore(ctx, key, 20.0); err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	rec := store.compositeScores["a.com|b.com"]
	if rec.Score != 100.0 {
		t.Errorf("expected score clamped to 100, got %f", rec.Score)
	}

	// Push below 0.
	store.compositeScores["a.com|b.com"] = &dbadapter.ScoreRecord{Score: 5.0, LastSeen: time.Now()}
	eng.cache.Delete(key.String())
	if err := eng.UpdateScore(ctx, key, -20.0); err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	rec = store.compositeScores["a.com|b.com"]
	if rec.Score != 0.0 {
		t.Errorf("expected score clamped to 0, got %f", rec.Score)
	}
}
