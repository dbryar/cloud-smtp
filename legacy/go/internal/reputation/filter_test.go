package reputation

import (
	"context"
	"log/slog"
	"testing"
	"time"

	"github.com/dbryar/cloud-smtp/internal/dbadapter"
	"github.com/dbryar/cloud-smtp/internal/gate"
	"github.com/dbryar/cloud-smtp/internal/smtp"
)

func TestGateFilter_Name(t *testing.T) {
	f := NewGateFilter(nil, nil, slog.Default())
	if f.Name() != "reputation_gate" {
		t.Errorf("Name() = %q, want %q", f.Name(), "reputation_gate")
	}
}

func TestExtractFilterDomain(t *testing.T) {
	tests := []struct {
		email string
		want  string
	}{
		{"user@example.com", "example.com"},
		{"USER@EXAMPLE.COM", "example.com"},
		{"nope", ""},
		{"", ""},
		{"@example.com", "example.com"},
	}
	for _, tt := range tests {
		got := extractFilterDomain(tt.email)
		if got != tt.want {
			t.Errorf("extractFilterDomain(%q) = %q, want %q", tt.email, got, tt.want)
		}
	}
}

func TestFilterResult_SMTPTypes(t *testing.T) {
	result := &smtp.FilterResult{
		Action:  smtp.FilterDefer,
		Code:    450,
		Message: "4.7.1 test",
	}
	if result.Action != smtp.FilterDefer {
		t.Errorf("expected FilterDefer")
	}
	if result.Code != 450 {
		t.Errorf("expected 450")
	}
	if smtp.FilterContinue != 0 {
		t.Errorf("FilterContinue should be 0")
	}
}

func TestGateFilter_EngineDecisions(t *testing.T) {
	store := newMockStore()
	cfg := DefaultConfig()
	engine := New(store, cfg)
	ctx := context.Background()

	// Unknown sender (neutral 50) → accept.
	action, score, err := engine.EvaluateGate(ctx, "mail.good.com", "good.com")
	if err != nil {
		t.Fatalf("EvaluateGate: %v", err)
	}
	if action != GateAccept {
		t.Errorf("expected accept for unknown sender, got %v (score=%v)", action, score)
	}

	// Low reputation sender → challenge.
	store.domainScores["bad.com"] = &dbadapter.ScoreRecord{Score: 30, LastSeen: time.Now()}
	action, score, _ = engine.EvaluateGate(ctx, "mail.bad.com", "bad.com")
	if action != GateChallenge {
		t.Errorf("expected challenge for score 30, got %v (score=%v)", action, score)
	}

	// Very low reputation → reject.
	store.domainScores["terrible.com"] = &dbadapter.ScoreRecord{Score: 3, LastSeen: time.Now()}
	action, _, _ = engine.EvaluateGate(ctx, "mail.terrible.com", "terrible.com")
	if action != GateReject {
		t.Errorf("expected reject for score 3, got %v", action)
	}
}

func TestGateFilter_ImplementsRCPTFilter(t *testing.T) {
	// Verify GateFilter satisfies the smtp.RCPTFilter interface at compile time.
	mockAdapter := gate.NewMockAdapter("http://localhost")
	g := gate.NewGate(nil, mockAdapter, gate.DefaultGateConfig())
	filter := NewGateFilter(New(newMockStore(), DefaultConfig()), g, slog.Default())

	var _ smtp.RCPTFilter = filter
}
