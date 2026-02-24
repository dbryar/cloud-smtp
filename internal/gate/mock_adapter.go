package gate

import (
	"context"
	"fmt"
	"sync"
	"time"
)

// MockAdapter is a payment adapter for testing. It stores challenges in memory
// and lets tests programmatically mark tokens as paid via MarkPaid.
type MockAdapter struct {
	mu         sync.Mutex
	challenges map[string]*Challenge
	paid       map[string]bool
	consumed   map[string]bool
	baseURL    string
}

// NewMockAdapter creates a MockAdapter with the given payment base URL.
func NewMockAdapter(baseURL string) *MockAdapter {
	return &MockAdapter{
		challenges: make(map[string]*Challenge),
		paid:       make(map[string]bool),
		consumed:   make(map[string]bool),
		baseURL:    baseURL,
	}
}

func (m *MockAdapter) Name() string { return "mock" }

// GenerateChallenge creates a mock challenge. The token is deterministic
// based on the request fields so repeated calls return the same token.
func (m *MockAdapter) GenerateChallenge(_ context.Context, req ChallengeRequest) (*Challenge, error) {
	token := GenerateTokenHash(req.MTADomain, req.SenderDomain, req.RecipientDomain)

	m.mu.Lock()
	defer m.mu.Unlock()

	if c, ok := m.challenges[token]; ok {
		return c, nil
	}

	c := &Challenge{
		Token:        token,
		PaymentURL:   fmt.Sprintf("%s/pay?token=%s", m.baseURL, token),
		Instructions: fmt.Sprintf("Send $%.2f to complete delivery. Visit %s/pay?token=%s", req.Cost, m.baseURL, token),
		ExpiresAt:    time.Now().Add(24 * time.Hour),
		Adapter:      "mock",
	}
	m.challenges[token] = c
	return c, nil
}

// VerifyPayment checks if a token has been paid via MarkPaid.
func (m *MockAdapter) VerifyPayment(_ context.Context, token string) error {
	m.mu.Lock()
	defer m.mu.Unlock()

	if m.consumed[token] {
		return ErrAlreadyUsed
	}

	if _, ok := m.challenges[token]; !ok {
		return ErrExpired
	}

	if !m.paid[token] {
		return ErrNotPaid
	}

	m.consumed[token] = true
	return nil
}

// MarkPaid programmatically marks a token as paid. For test use only.
// Also registers the token as a known challenge if not already present,
// so that VerifyPayment can find it.
func (m *MockAdapter) MarkPaid(token string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.paid[token] = true
	if _, ok := m.challenges[token]; !ok {
		m.challenges[token] = &Challenge{
			Token:     token,
			ExpiresAt: time.Now().Add(24 * time.Hour),
			Adapter:   "mock",
		}
	}
}

// Reset clears all state. For test use only.
func (m *MockAdapter) Reset() {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.challenges = make(map[string]*Challenge)
	m.paid = make(map[string]bool)
	m.consumed = make(map[string]bool)
}
