package reputation

import (
	"context"
	"fmt"
	"log/slog"
	"strings"

	"github.com/dbryar/cloud-smtp/internal/gate"
	"github.com/dbryar/cloud-smtp/internal/smtp"
)

// GateFilter implements smtp.RCPTFilter. It evaluates sender reputation at
// RCPT TO and challenges low-reputation senders with a 450 payment URL.
type GateFilter struct {
	engine *Engine
	gate   *gate.Gate
	logger *slog.Logger
}

// NewGateFilter creates a GateFilter backed by the given engine and payment gate.
func NewGateFilter(engine *Engine, g *gate.Gate, logger *slog.Logger) *GateFilter {
	return &GateFilter{engine: engine, gate: g, logger: logger}
}

func (f *GateFilter) Name() string { return "reputation_gate" }

// CheckRCPT evaluates the sender's reputation and returns:
//   - nil (continue) for accepted senders (score >= 50) or on error (fail-open)
//   - FilterResult with 450 for challenged senders (5 <= score < 50)
//   - FilterResult with 450 for rejected senders (score < 5) — always temporary
func (f *GateFilter) CheckRCPT(ctx context.Context, session *smtp.Session, rcptTo string) (*smtp.FilterResult, error) {
	ehlo := session.EHLOHostname()
	mailFrom := session.MailFrom()
	senderDomain := extractFilterDomain(mailFrom)
	mtaDomain := ExtractOrgDomain(ehlo)

	// Evaluate reputation.
	action, score, err := f.engine.EvaluateGate(ctx, ehlo, senderDomain)
	if err != nil {
		f.logger.Warn("reputation gate error, failing open", "error", err, "ehlo", ehlo)
		return nil, nil // Fail open
	}

	f.logger.Debug("reputation gate evaluated",
		"ehlo", ehlo, "mtaDomain", mtaDomain, "senderDomain", senderDomain,
		"mailFrom", mailFrom, "action", action, "score", score)

	if action == GateAccept {
		return nil, nil
	}

	if action == GateReject {
		f.logger.Info("reputation gate reject", "score", score, "ehlo", ehlo, "from", mailFrom)
		return &smtp.FilterResult{
			Action:  smtp.FilterDefer,
			Code:    450,
			Message: "4.7.1 Sender verification required",
		}, nil
	}

	// GateChallenge — check payment gate for token status.
	result, err := f.gate.CheckGate(ctx, mtaDomain, mailFrom, rcptTo, score)
	if err != nil {
		f.logger.Warn("payment gate error, failing open", "error", err)
		return nil, nil // Fail open
	}

	if result.Action == gate.ActionAccept {
		f.logger.Info("reputation gate accept via payment", "score", score, "token", result.TokenHash)
		return nil, nil
	}

	f.logger.Info("reputation gate challenge", "score", score, "cost", result.Cost, "url", result.PaymentURL)
	return &smtp.FilterResult{
		Action:  smtp.FilterDefer,
		Code:    450,
		Message: fmt.Sprintf("4.7.1 Sender verification required; visit %s", result.PaymentURL),
	}, nil
}

// extractFilterDomain extracts the domain from a MAIL FROM address.
func extractFilterDomain(email string) string {
	parts := strings.SplitN(email, "@", 2)
	if len(parts) != 2 {
		return ""
	}
	return strings.ToLower(parts[1])
}
