package gate

import (
	"context"
	"testing"
)

func TestMockAdapter_Name(t *testing.T) {
	m := NewMockAdapter("http://localhost")
	if m.Name() != "mock" {
		t.Errorf("Name() = %q, want %q", m.Name(), "mock")
	}
}

func TestMockAdapter_GenerateChallenge(t *testing.T) {
	m := NewMockAdapter("http://localhost:8080")
	ctx := context.Background()

	req := ChallengeRequest{
		MTADomain:       "bigcorp.com",
		SenderDomain:    "bigcorp.com",
		RecipientDomain: "example.com",
		Cost:            1.00,
	}

	c1, err := m.GenerateChallenge(ctx, req)
	if err != nil {
		t.Fatalf("GenerateChallenge: %v", err)
	}
	if c1.Token == "" {
		t.Error("Token should not be empty")
	}
	if c1.Adapter != "mock" {
		t.Errorf("Adapter = %q, want %q", c1.Adapter, "mock")
	}

	// Same request returns same challenge (idempotent).
	c2, err := m.GenerateChallenge(ctx, req)
	if err != nil {
		t.Fatalf("GenerateChallenge (2nd): %v", err)
	}
	if c1.Token != c2.Token {
		t.Errorf("idempotent: got different tokens %q vs %q", c1.Token, c2.Token)
	}
}

func TestMockAdapter_VerifyPayment(t *testing.T) {
	m := NewMockAdapter("http://localhost:8080")
	ctx := context.Background()

	req := ChallengeRequest{
		MTADomain:       "bigcorp.com",
		SenderDomain:    "bigcorp.com",
		RecipientDomain: "example.com",
		Cost:            1.00,
	}
	c, _ := m.GenerateChallenge(ctx, req)

	// Not paid yet.
	if err := m.VerifyPayment(ctx, c.Token); err != ErrNotPaid {
		t.Errorf("VerifyPayment before pay = %v, want ErrNotPaid", err)
	}

	// Mark paid.
	m.MarkPaid(c.Token)

	// First verify succeeds and consumes.
	if err := m.VerifyPayment(ctx, c.Token); err != nil {
		t.Errorf("VerifyPayment after pay = %v, want nil", err)
	}

	// Second verify returns ErrAlreadyUsed.
	if err := m.VerifyPayment(ctx, c.Token); err != ErrAlreadyUsed {
		t.Errorf("VerifyPayment after consume = %v, want ErrAlreadyUsed", err)
	}
}

func TestMockAdapter_VerifyUnknownToken(t *testing.T) {
	m := NewMockAdapter("http://localhost:8080")
	ctx := context.Background()

	if err := m.VerifyPayment(ctx, "nonexistent"); err != ErrExpired {
		t.Errorf("VerifyPayment unknown = %v, want ErrExpired", err)
	}
}

func TestMockAdapter_Reset(t *testing.T) {
	m := NewMockAdapter("http://localhost:8080")
	ctx := context.Background()

	req := ChallengeRequest{
		MTADomain:       "test.com",
		SenderDomain:    "test.com",
		RecipientDomain: "example.com",
		Cost:            0.50,
	}
	c, _ := m.GenerateChallenge(ctx, req)
	m.MarkPaid(c.Token)

	m.Reset()

	// After reset, token should be expired (unknown).
	if err := m.VerifyPayment(ctx, c.Token); err != ErrExpired {
		t.Errorf("after reset: VerifyPayment = %v, want ErrExpired", err)
	}
}
