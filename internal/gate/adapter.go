// Package gate implements the payment gate for the economic ingress control system.
package gate

import (
	"context"
	"errors"
	"time"
)

// PaymentAdapter is the pluggable payment backend interface.
// Implementations must be safe for concurrent use.
type PaymentAdapter interface {
	// Name returns the adapter identifier (e.g. "mock", "web3", "stripe").
	Name() string

	// GenerateChallenge creates a new challenge for the given gate context.
	GenerateChallenge(ctx context.Context, req ChallengeRequest) (*Challenge, error)

	// VerifyPayment checks whether the sender has fulfilled the challenge.
	// Returns nil if payment is confirmed. Returns ErrNotPaid if not yet paid.
	VerifyPayment(ctx context.Context, token string) error
}

// ChallengeRequest contains the context needed to generate a challenge.
type ChallengeRequest struct {
	MTADomain       string  // Organizational domain of sending MTA
	SenderDomain    string  // MAIL FROM domain
	RecipientDomain string  // RCPT TO domain
	Cost            float64 // Cost in USD from the convex cost curve
}

// Challenge represents a payment challenge issued to a gated sender.
type Challenge struct {
	Token        string    // Opaque token identifier
	PaymentURL   string    // URL for payment page
	Instructions string    // Human-readable instructions for SMTP response
	ExpiresAt    time.Time // Deadline for payment
	Adapter      string    // Which adapter issued this challenge
}

// Sentinel errors for payment verification.
var (
	ErrNotPaid     = errors.New("payment not received")
	ErrExpired     = errors.New("challenge expired")
	ErrAlreadyUsed = errors.New("token already consumed")
)
