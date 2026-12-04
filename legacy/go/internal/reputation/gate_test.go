package reputation

import (
	"context"
	"testing"
	"time"

	"github.com/dbryar/cloud-smtp/internal/dbadapter"
)

func TestEvaluateGate(t *testing.T) {
	tests := []struct {
		name       string
		score      float64
		wantAction GateAction
	}{
		{"high reputation accepts", 80.0, GateAccept},
		{"at threshold accepts", 50.0, GateAccept},
		{"just below threshold challenges", 49.9, GateChallenge},
		{"mid-range challenges", 25.0, GateChallenge},
		{"at reject floor challenges", 5.0, GateChallenge},
		{"below reject floor rejects", 4.9, GateReject},
		{"zero rejects", 0.0, GateReject},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			store := newMockStore()
			store.compositeScores["example.com|sender.com"] = &dbadapter.ScoreRecord{
				Score:    tt.score,
				LastSeen: time.Now(),
			}

			eng := New(store, DefaultConfig())
			action, score, err := eng.EvaluateGate(context.Background(), "mail.example.com", "sender.com")
			if err != nil {
				t.Fatalf("unexpected error: %v", err)
			}
			if action != tt.wantAction {
				t.Errorf("EvaluateGate(score=%.1f) = %s, want %s", tt.score, action, tt.wantAction)
			}
			// Score should approximately match (may have tiny decay).
			if score < tt.score-0.5 || score > tt.score+0.5 {
				t.Errorf("expected score ~%.1f, got %.2f", tt.score, score)
			}
		})
	}
}

func TestEvaluateGateUnknownSender(t *testing.T) {
	store := newMockStore()
	eng := New(store, DefaultConfig())

	action, score, err := eng.EvaluateGate(context.Background(), "unknown.example.com", "new-sender.com")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	// Unknown senders get Neutral (50) which equals the threshold -> Accept.
	if action != GateAccept {
		t.Errorf("expected Accept for unknown sender, got %s", action)
	}
	if score != Neutral {
		t.Errorf("expected neutral score %.1f, got %.1f", Neutral, score)
	}
}

func TestEvaluateGateFailOpen(t *testing.T) {
	store := &errorStore{}
	eng := New(store, DefaultConfig())

	action, score, err := eng.EvaluateGate(context.Background(), "err.example.com", "bad.com")
	if err != nil {
		t.Fatalf("unexpected error (should fail open): %v", err)
	}
	if action != GateAccept {
		t.Errorf("expected Accept on error (fail open), got %s", action)
	}
	if score != Neutral {
		t.Errorf("expected neutral score on error, got %.1f", score)
	}
}

func TestEvaluateGateCustomThresholds(t *testing.T) {
	store := newMockStore()
	store.compositeScores["example.com|sender.com"] = &dbadapter.ScoreRecord{
		Score:    45.0,
		LastSeen: time.Now(),
	}

	cfg := DefaultConfig()
	cfg.GateThreshold = 40.0
	cfg.RejectFloor = 10.0
	eng := New(store, cfg)

	action, _, err := eng.EvaluateGate(context.Background(), "mail.example.com", "sender.com")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if action != GateAccept {
		t.Errorf("expected Accept with custom threshold 40, got %s", action)
	}
}

// errorStore always returns errors to test fail-open behaviour.
type errorStore struct{}

func (e *errorStore) GetCompositeScore(context.Context, string, string) (*dbadapter.ScoreRecord, error) {
	return nil, context.DeadlineExceeded
}
func (e *errorStore) GetDomainScore(context.Context, string) (*dbadapter.ScoreRecord, error) {
	return nil, context.DeadlineExceeded
}
func (e *errorStore) GetSenderScore(context.Context, string) (*dbadapter.ScoreRecord, error) {
	return nil, context.DeadlineExceeded
}
func (e *errorStore) UpsertCompositeScore(context.Context, string, string, float64) error {
	return context.DeadlineExceeded
}
func (e *errorStore) UpsertDomainScore(context.Context, string, float64) error {
	return context.DeadlineExceeded
}
