package smtpd

import (
	"context"
	"fmt"
	"log/slog"
	"strings"

	"github.com/dbryar/cloud-smtp/internal/reputation"
	smtpserver "github.com/dbryar/cloud-smtp/internal/smtp"
	"github.com/dbryar/cloud-smtp/internal/trust"
)

// FeedbackProcessor is called after successful delivery to update reputation.
type FeedbackProcessor interface {
	ProcessOutcome(ctx context.Context, outcome reputation.FeedbackOutcome) error
}

// InboundHandler processes incoming SMTP messages in the standalone SMTP service.
// Flow: parse → trust score → rule engine → deliver via HTTP.
// No recipient resolution, threading, or direct storage — those are the mail store's job.
type InboundHandler struct {
	trustScorer *trust.Scorer
	ruleEngine  *trust.RuleEngine
	delivery    DeliveryBackend
	feedback    FeedbackProcessor
	logger      *slog.Logger
}

// NewInboundHandler creates the SMTP service inbound handler.
func NewInboundHandler(
	trustScorer *trust.Scorer,
	delivery DeliveryBackend,
	logger *slog.Logger,
) *InboundHandler {
	return &InboundHandler{
		trustScorer: trustScorer,
		delivery:    delivery,
		logger:      logger,
	}
}

// SetRuleEngine attaches a rule engine for global classification.
func (h *InboundHandler) SetRuleEngine(re *trust.RuleEngine) {
	h.ruleEngine = re
}

// SetFeedbackProcessor attaches a reputation feedback processor.
func (h *InboundHandler) SetFeedbackProcessor(fp FeedbackProcessor) {
	h.feedback = fp
}

// HandleMessage processes an inbound SMTP message.
// Implements smtp.MessageHandler.
func (h *InboundHandler) HandleMessage(ctx context.Context, msg *smtpserver.InboundMessage) error {
	// 1. Parse the raw email
	parsed, err := ParseEmail(msg.Data)
	if err != nil {
		h.logger.Warn("failed to parse email", "error", err, "from", msg.MailFrom)
		return fmt.Errorf("parse email: %w", err)
	}

	remoteIP := ExtractIP(msg.RemoteAddr)

	// 2. Trust scoring (on SMTP's own DB)
	fromDomain := ""
	if parts := strings.SplitN(parsed.From, "@", 2); len(parts) == 2 {
		fromDomain = parts[1]
	}

	trustCtx := &trust.InboundContext{
		RemoteIP:    remoteIP,
		FromAddress: parsed.From,
		FromDomain:  fromDomain,
		SPFResult:   "none",
		DKIMResult:  "none",
		DMARCResult: "none",
	}
	score, err := h.trustScorer.Calculate(ctx, trustCtx)
	if err != nil {
		return fmt.Errorf("trust scoring: %w", err)
	}

	// 3. Block if trust level is "blocked"
	if score.Level == trust.LevelBlocked {
		h.logger.Info("message blocked by trust engine",
			"from", parsed.From,
			"score", score.Score,
			"level", score.Level,
		)
		return fmt.Errorf("message blocked: trust score %.1f", score.Score)
	}

	// 4. Rule engine evaluation (global rules only, mailboxID=nil)
	if h.ruleEngine != nil {
		ruleCtx := &trust.RuleContext{
			FromAddress: parsed.From,
			FromDomain:  fromDomain,
			Subject:     parsed.Subject,
			TrustScore:  score.Score,
			MailboxID:   nil, // Global rules only
		}
		ruleResult, err := h.ruleEngine.Evaluate(ctx, ruleCtx)
		if err != nil {
			h.logger.Warn("rule evaluation failed", "error", err)
		} else if ruleResult.Matched {
			h.logger.Info("rule matched",
				"rule", ruleResult.Rule.Name,
				"action", ruleResult.Action,
				"from", parsed.From,
			)
			switch ruleResult.Action {
			case "block":
				return fmt.Errorf("message blocked by rule: %s", ruleResult.Rule.Name)
			case "quarantine":
				h.logger.Info("message quarantined", "rule", ruleResult.Rule.Name)
			case "allow":
				score.Score = 100
				score.Level = trust.LevelVerified
			case "tag", "flag":
				h.logger.Info("message tagged/flagged", "rule", ruleResult.Rule.Name)
			}
		}
	}

	// 5. Build delivery envelope
	env := &DeliveryEnvelope{
		EnvelopeFrom:    msg.MailFrom,
		EnvelopeTo:      msg.RcptTo,
		RemoteAddr:      msg.RemoteAddr,
		RawMessage:      EncodeRawMessage(msg.Data),
		TrustScore:      score.Score,
		TrustLevel:      string(score.Level),
		SPFResult:       trustCtx.SPFResult,
		DKIMResult:      trustCtx.DKIMResult,
		DMARCResult:     trustCtx.DMARCResult,
		ReputationScore: score.Score,
		ReceivedAt:      msg.ReceivedAt,
	}

	// 6. Deliver via HTTP to mail store
	result, err := h.delivery.Deliver(ctx, env)
	if err != nil {
		h.logger.Error("delivery failed",
			"from", msg.MailFrom,
			"to", msg.RcptTo,
			"error", err,
		)
		return fmt.Errorf("delivery: %w", err)
	}

	h.logger.Info("message delivered",
		"from", msg.MailFrom,
		"recipients", len(msg.RcptTo),
		"stored", len(result.Stored),
		"failed", len(result.Failed),
		"trustScore", score.Score,
		"trustLevel", score.Level,
	)

	// 7. Post-delivery reputation feedback (async)
	if h.feedback != nil && len(result.Stored) > 0 {
		go func() {
			for _, stored := range result.Stored {
				if err := h.feedback.ProcessOutcome(context.Background(), reputation.FeedbackOutcome{
					MessageID:     stored.MessageID,
					OutcomeType:   reputation.OutcomeDelivered,
					SenderAddress: parsed.From,
					SenderDomain:  fromDomain,
					Source:        "smtpd",
				}); err != nil {
					h.logger.Warn("feedback processing failed", "error", err)
				}
			}
		}()
	}

	return nil
}
