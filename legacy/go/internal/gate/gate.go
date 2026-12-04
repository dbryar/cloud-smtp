package gate

import (
	"context"
	"fmt"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgtype"
	"github.com/dbryar/cloud-smtp/internal/db"
)

// GateAction represents the decision made by the payment gate.
type GateAction string

const (
	ActionAccept    GateAction = "accept"
	ActionChallenge GateAction = "challenge"
	ActionReject    GateAction = "reject"
)

// GateResult holds the result of a gate check.
type GateResult struct {
	Action     GateAction
	Score      float64
	PaymentURL string  // Only set for ActionChallenge
	Cost       float64 // Only set for ActionChallenge
	TokenHash  string
}

// TokenStore abstracts database operations for the payment gate.
type TokenStore interface {
	GetPaymentToken(ctx context.Context, hash string) (db.PaymentGateToken, error)
	GetPaymentTokenByFields(ctx context.Context, mtaDomain, mailFrom, rcptTo string) (db.PaymentGateToken, error)
	CreatePaymentToken(ctx context.Context, params db.CreatePaymentTokenParams) (db.PaymentGateToken, error)
	ConsumePaymentToken(ctx context.Context, hash string) (int64, error)
	UpdatePaymentTokenStatus(ctx context.Context, params db.UpdatePaymentTokenStatusParams) error
	DeletePaymentToken(ctx context.Context, hash string) error
}

// Gate implements the payment gate logic for RCPT TO checks.
type Gate struct {
	store       TokenStore
	adapter     PaymentAdapter
	costCfg     CostConfig
	baseURL     string
	walletAddr  string
	tokenExpiry time.Duration
}

// GateConfig holds configuration for the payment gate.
type GateConfig struct {
	CostConfig  CostConfig
	BaseURL     string        // Base URL for payment page (e.g. "https://mail.example.com")
	WalletAddr  string        // Recipient wallet address
	TokenExpiry time.Duration // How long tokens are valid. Default: 24h
}

// DefaultGateConfig returns sensible defaults.
func DefaultGateConfig() GateConfig {
	return GateConfig{
		CostConfig:  DefaultCostConfig(),
		BaseURL:     "http://localhost:8080",
		WalletAddr:  "0x0000000000000000000000000000000000000000",
		TokenExpiry: 24 * time.Hour,
	}
}

// NewGate creates a payment gate with the given store and adapter.
func NewGate(store TokenStore, adapter PaymentAdapter, cfg GateConfig) *Gate {
	if cfg.TokenExpiry == 0 {
		cfg.TokenExpiry = 24 * time.Hour
	}
	return &Gate{
		store:       store,
		adapter:     adapter,
		costCfg:     cfg.CostConfig,
		baseURL:     cfg.BaseURL,
		walletAddr:  cfg.WalletAddr,
		tokenExpiry: cfg.TokenExpiry,
	}
}

// CheckGate is called by the reputation gate filter at RCPT TO.
// It checks the score and either accepts, challenges, or rejects the sender.
func (g *Gate) CheckGate(ctx context.Context, mtaDomain, mailFrom, rcptTo string, score float64) (*GateResult, error) {
	if score >= 50 {
		return &GateResult{Action: ActionAccept, Score: score}, nil
	}
	if score < 5 {
		return &GateResult{Action: ActionReject, Score: score}, nil
	}

	tokenHash := GenerateTokenHash(mtaDomain, mailFrom, rcptTo)

	// Check for existing token by fields (finds pending or paid tokens).
	token, err := g.store.GetPaymentTokenByFields(ctx, mtaDomain, mailFrom, rcptTo)
	if err != nil && err != pgx.ErrNoRows {
		return nil, fmt.Errorf("looking up token: %w", err)
	}

	// Paid token found — consume it (burn) and accept.
	if err == nil && token.Status == "paid" {
		consumed, consumeErr := g.store.ConsumePaymentToken(ctx, token.Hash)
		if consumeErr != nil {
			return nil, fmt.Errorf("consuming token: %w", consumeErr)
		}
		if consumed > 0 {
			return &GateResult{
				Action:    ActionAccept,
				Score:     score,
				TokenHash: token.Hash,
			}, nil
		}
		// Race: someone else consumed it. Fall through to create new.
	}

	// Pending token exists — return same challenge URL.
	if err == nil && token.Status == "pending" {
		cost := numericToFloat(token.CostUsd)
		return &GateResult{
			Action:     ActionChallenge,
			Score:      score,
			PaymentURL: fmt.Sprintf("%s/pay?token=%s", g.baseURL, token.Hash),
			Cost:       cost,
			TokenHash:  token.Hash,
		}, nil
	}

	// No usable token — delete any consumed/expired token with same hash, then create new.
	cost := CalculateCost(score, g.costCfg)

	// Delete stale token with same hash (consumed or expired) before re-creating.
	existingToken, lookupErr := g.store.GetPaymentToken(ctx, tokenHash)
	if lookupErr == nil && (existingToken.Status == "consumed" || existingToken.Status == "expired") {
		_ = g.store.DeletePaymentToken(ctx, tokenHash)
	}

	newToken, err := g.store.CreatePaymentToken(ctx, db.CreatePaymentTokenParams{
		Hash:       tokenHash,
		MtaDomain:  mtaDomain,
		MailFrom:   mailFrom,
		RcptTo:     rcptTo,
		CostUsd:    floatToNumeric(cost),
		WalletAddr: g.walletAddr,
		ExpiresAt:  pgtype.Timestamptz{Time: time.Now().Add(g.tokenExpiry), Valid: true},
	})
	if err != nil {
		return nil, fmt.Errorf("creating token: %w", err)
	}

	return &GateResult{
		Action:     ActionChallenge,
		Score:      score,
		PaymentURL: fmt.Sprintf("%s/pay?token=%s", g.baseURL, newToken.Hash),
		Cost:       cost,
		TokenHash:  newToken.Hash,
	}, nil
}

// numericToFloat converts a pgtype.Numeric to float64.
func numericToFloat(n pgtype.Numeric) float64 {
	f, _ := n.Float64Value()
	return f.Float64
}

// floatToNumeric converts a float64 to pgtype.Numeric.
func floatToNumeric(f float64) pgtype.Numeric {
	var n pgtype.Numeric
	_ = n.Scan(fmt.Sprintf("%.2f", f))
	return n
}
