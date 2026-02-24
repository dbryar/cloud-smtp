package reputation

import (
	"context"
	"log/slog"
	"testing"
	"time"

	"github.com/dbryar/cloud-smtp/internal/db"
	"github.com/dbryar/cloud-smtp/internal/dbadapter"
)

// mockFeedbackStore records InsertFeedbackEvent calls.
type mockFeedbackStore struct {
	events []db.InsertFeedbackEventParams
}

func (m *mockFeedbackStore) InsertFeedbackEvent(_ context.Context, params db.InsertFeedbackEventParams) (db.FeedbackEvent, error) {
	m.events = append(m.events, params)
	return db.FeedbackEvent{}, nil
}

func TestFeedbackProcessor_PositiveOutcomes(t *testing.T) {
	store := newMockStore()
	store.domainScores["example.com"] = &dbadapter.ScoreRecord{Score: 50, LastSeen: time.Now()}
	engine := New(store, DefaultConfig())
	fbStore := &mockFeedbackStore{}
	proc := NewFeedbackProcessor(engine, fbStore, slog.Default())

	ctx := context.Background()
	outcome := FeedbackOutcome{
		MessageID:    1,
		OutcomeType:  OutcomeDelivered,
		SenderDomain: "example.com",
		Source:       "pipeline",
	}

	if err := proc.ProcessOutcome(ctx, outcome); err != nil {
		t.Fatalf("ProcessOutcome: %v", err)
	}

	// Score should have increased by +1 (LinearGain for delivered).
	// Engine uses domain score when only SenderDomain is set.
	score, _ := engine.ResolveScore(ctx, CompositeKey{SenderDomain: "example.com"})
	if score <= 50 {
		t.Errorf("expected score > 50 after delivery, got %v", score)
	}

	if len(fbStore.events) != 1 {
		t.Errorf("expected 1 event, got %d", len(fbStore.events))
	}
}

func TestFeedbackProcessor_NegativeOutcome(t *testing.T) {
	store := newMockStore()
	store.domainScores["spammer.com"] = &dbadapter.ScoreRecord{Score: 45, LastSeen: time.Now()}
	engine := New(store, DefaultConfig())
	fbStore := &mockFeedbackStore{}
	proc := NewFeedbackProcessor(engine, fbStore, slog.Default())

	ctx := context.Background()
	outcome := FeedbackOutcome{
		MessageID:    2,
		OutcomeType:  OutcomeUserSpam,
		SenderDomain: "spammer.com",
		Source:       "user",
	}

	if err := proc.ProcessOutcome(ctx, outcome); err != nil {
		t.Fatalf("ProcessOutcome: %v", err)
	}

	score, _ := engine.ResolveScore(ctx, CompositeKey{SenderDomain: "spammer.com"})
	if score >= 45 {
		t.Errorf("expected score < 45 after spam report, got %v", score)
	}
}

func TestFeedbackProcessor_MultipleDeliveries(t *testing.T) {
	store := newMockStore()
	store.domainScores["sender.com"] = &dbadapter.ScoreRecord{Score: 50, LastSeen: time.Now()}
	engine := New(store, DefaultConfig())
	fbStore := &mockFeedbackStore{}
	proc := NewFeedbackProcessor(engine, fbStore, slog.Default())

	ctx := context.Background()

	for i := int64(1); i <= 5; i++ {
		proc.ProcessOutcome(ctx, FeedbackOutcome{
			MessageID:    i,
			OutcomeType:  OutcomeDelivered,
			SenderDomain: "sender.com",
			Source:       "pipeline",
		})
	}

	score, _ := engine.ResolveScore(ctx, CompositeKey{SenderDomain: "sender.com"})
	if score <= 50 {
		t.Errorf("expected score > 50 after 5 deliveries, got %v", score)
	}
}

func TestFeedbackProcessor_RepliedBoost(t *testing.T) {
	store := newMockStore()
	store.domainScores["friend.com"] = &dbadapter.ScoreRecord{Score: 50, LastSeen: time.Now()}
	engine := New(store, DefaultConfig())
	fbStore := &mockFeedbackStore{}
	proc := NewFeedbackProcessor(engine, fbStore, slog.Default())

	ctx := context.Background()
	proc.ProcessOutcome(ctx, FeedbackOutcome{
		MessageID:    1,
		OutcomeType:  OutcomeReplied,
		SenderDomain: "friend.com",
		Source:       "user",
	})

	score, _ := engine.ResolveScore(ctx, CompositeKey{SenderDomain: "friend.com"})
	// Replied gives +5 (allowlisted quality).
	if score < 54 {
		t.Errorf("expected score >= 55 after reply, got %v", score)
	}
}
