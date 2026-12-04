package gate

import (
	"context"
	"fmt"
	"testing"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgtype"
	"github.com/dbryar/cloud-smtp/internal/db"
)

// mockTokenStore implements TokenStore for tests.
type mockTokenStore struct {
	tokens map[string]db.PaymentGateToken
}

func newMockTokenStore() *mockTokenStore {
	return &mockTokenStore{tokens: make(map[string]db.PaymentGateToken)}
}

func (s *mockTokenStore) GetPaymentToken(_ context.Context, hash string) (db.PaymentGateToken, error) {
	t, ok := s.tokens[hash]
	if !ok {
		return db.PaymentGateToken{}, pgx.ErrNoRows
	}
	return t, nil
}

func (s *mockTokenStore) GetPaymentTokenByFields(_ context.Context, mtaDomain, mailFrom, rcptTo string) (db.PaymentGateToken, error) {
	for _, t := range s.tokens {
		if t.MtaDomain == mtaDomain && t.MailFrom == mailFrom && t.RcptTo == rcptTo &&
			(t.Status == "pending" || t.Status == "paid") {
			return t, nil
		}
	}
	return db.PaymentGateToken{}, pgx.ErrNoRows
}

func (s *mockTokenStore) CreatePaymentToken(_ context.Context, params db.CreatePaymentTokenParams) (db.PaymentGateToken, error) {
	t := db.PaymentGateToken{
		Hash:       params.Hash,
		MtaDomain:  params.MtaDomain,
		MailFrom:   params.MailFrom,
		RcptTo:     params.RcptTo,
		CostUsd:    params.CostUsd,
		Status:     "pending",
		WalletAddr: params.WalletAddr,
		CreatedAt:  pgtype.Timestamptz{Time: time.Now(), Valid: true},
		ExpiresAt:  params.ExpiresAt,
	}
	s.tokens[params.Hash] = t
	return t, nil
}

func (s *mockTokenStore) ConsumePaymentToken(_ context.Context, hash string) (int64, error) {
	t, ok := s.tokens[hash]
	if !ok || t.Status != "paid" {
		return 0, nil
	}
	t.Status = "consumed"
	t.ConsumedAt = pgtype.Timestamptz{Time: time.Now(), Valid: true}
	s.tokens[hash] = t
	return 1, nil
}

func (s *mockTokenStore) UpdatePaymentTokenStatus(_ context.Context, params db.UpdatePaymentTokenStatusParams) error {
	t, ok := s.tokens[params.Hash]
	if !ok {
		return fmt.Errorf("token not found")
	}
	t.Status = params.Status
	t.PaidAt = params.PaidAt
	t.ConsumedAt = params.ConsumedAt
	t.TxHash = params.TxHash
	s.tokens[params.Hash] = t
	return nil
}

func (s *mockTokenStore) DeletePaymentToken(_ context.Context, hash string) error {
	delete(s.tokens, hash)
	return nil
}

// markPaid is a test helper to mark a token as paid in the mock store.
func (s *mockTokenStore) markPaid(hash string) {
	t := s.tokens[hash]
	t.Status = "paid"
	t.PaidAt = pgtype.Timestamptz{Time: time.Now(), Valid: true}
	s.tokens[hash] = t
}

func TestCheckGate_AcceptHighScore(t *testing.T) {
	g := NewGate(newMockTokenStore(), NewMockAdapter("http://localhost"), DefaultGateConfig())
	ctx := context.Background()

	result, err := g.CheckGate(ctx, "bigcorp.com", "user@bigcorp.com", "admin@example.com", 75)
	if err != nil {
		t.Fatalf("CheckGate: %v", err)
	}
	if result.Action != ActionAccept {
		t.Errorf("Action = %v, want accept", result.Action)
	}
}

func TestCheckGate_RejectVeryLowScore(t *testing.T) {
	g := NewGate(newMockTokenStore(), NewMockAdapter("http://localhost"), DefaultGateConfig())
	ctx := context.Background()

	result, err := g.CheckGate(ctx, "spammer.com", "spam@spammer.com", "admin@example.com", 3)
	if err != nil {
		t.Fatalf("CheckGate: %v", err)
	}
	if result.Action != ActionReject {
		t.Errorf("Action = %v, want reject", result.Action)
	}
}

func TestCheckGate_ChallengeNewToken(t *testing.T) {
	store := newMockTokenStore()
	g := NewGate(store, NewMockAdapter("http://localhost:8080"), DefaultGateConfig())
	ctx := context.Background()

	result, err := g.CheckGate(ctx, "unknown.com", "user@unknown.com", "admin@example.com", 30)
	if err != nil {
		t.Fatalf("CheckGate: %v", err)
	}
	if result.Action != ActionChallenge {
		t.Errorf("Action = %v, want challenge", result.Action)
	}
	if result.PaymentURL == "" {
		t.Error("PaymentURL should not be empty")
	}
	if result.Cost <= 0 {
		t.Error("Cost should be positive")
	}
	if result.TokenHash == "" {
		t.Error("TokenHash should not be empty")
	}
}

func TestCheckGate_ChallengeExistingPending(t *testing.T) {
	store := newMockTokenStore()
	g := NewGate(store, NewMockAdapter("http://localhost:8080"), DefaultGateConfig())
	ctx := context.Background()

	// First call creates the token.
	r1, _ := g.CheckGate(ctx, "unknown.com", "user@unknown.com", "admin@example.com", 30)

	// Second call returns same token.
	r2, _ := g.CheckGate(ctx, "unknown.com", "user@unknown.com", "admin@example.com", 30)

	if r1.TokenHash != r2.TokenHash {
		t.Errorf("expected same token hash, got %q vs %q", r1.TokenHash, r2.TokenHash)
	}
	if r2.Action != ActionChallenge {
		t.Errorf("Action = %v, want challenge", r2.Action)
	}
}

func TestCheckGate_AcceptPaidToken(t *testing.T) {
	store := newMockTokenStore()
	g := NewGate(store, NewMockAdapter("http://localhost:8080"), DefaultGateConfig())
	ctx := context.Background()

	// Create a token via challenge.
	r1, _ := g.CheckGate(ctx, "sender.com", "user@sender.com", "admin@example.com", 30)
	if r1.Action != ActionChallenge {
		t.Fatalf("expected challenge, got %v", r1.Action)
	}

	// Mark as paid in the store.
	store.markPaid(r1.TokenHash)

	// Retry should accept and consume.
	r2, err := g.CheckGate(ctx, "sender.com", "user@sender.com", "admin@example.com", 30)
	if err != nil {
		t.Fatalf("CheckGate retry: %v", err)
	}
	if r2.Action != ActionAccept {
		t.Errorf("Action = %v, want accept after payment", r2.Action)
	}
}

func TestCheckGate_ConsumedTokenCreatesNew(t *testing.T) {
	store := newMockTokenStore()
	g := NewGate(store, NewMockAdapter("http://localhost:8080"), DefaultGateConfig())
	ctx := context.Background()

	// Create and pay token.
	r1, _ := g.CheckGate(ctx, "sender.com", "user@sender.com", "admin@example.com", 30)
	store.markPaid(r1.TokenHash)

	// Consume it.
	g.CheckGate(ctx, "sender.com", "user@sender.com", "admin@example.com", 30)

	// Next check should create a new challenge (old token is consumed).
	r3, _ := g.CheckGate(ctx, "sender.com", "user@sender.com", "admin@example.com", 30)
	if r3.Action != ActionChallenge {
		t.Errorf("Action = %v, want challenge after consumed", r3.Action)
	}
}
