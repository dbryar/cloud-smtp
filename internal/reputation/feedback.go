package reputation

import (
	"context"
	"log/slog"

	"github.com/jackc/pgx/v5/pgtype"
	"github.com/dbryar/cloud-smtp/internal/db"
)

// OutcomeType represents the type of feedback outcome.
type OutcomeType string

const (
	OutcomeDelivered   OutcomeType = "delivered"    // +1 linear gain
	OutcomeRead        OutcomeType = "user_opened"  // +2 linear gain
	OutcomeReplied     OutcomeType = "user_replied" // +5 linear gain (allowlisted)
	OutcomeRuleBlocked OutcomeType = "rule_blocked" // -5 base convex loss
	OutcomeFiltered    OutcomeType = "filtered"     // -10 base convex loss
	OutcomeUserSpam    OutcomeType = "user_spam"    // -25 base convex loss
	OutcomeUserBlocked OutcomeType = "user_blocked" // -50 base convex loss
)

// FeedbackOutcome describes a feedback event for score updates.
type FeedbackOutcome struct {
	MessageID       int64
	OutcomeType     OutcomeType
	SenderAddress   string
	SenderDomain    string
	DKIMFingerprint string
	MailboxID       int64
	Source          string // "pipeline", "user", "agent"
}

// FeedbackStore abstracts the DB calls needed for feedback processing.
type FeedbackStore interface {
	InsertFeedbackEvent(ctx context.Context, params db.InsertFeedbackEventParams) (db.FeedbackEvent, error)
}

// FeedbackProcessor handles post-delivery score updates.
type FeedbackProcessor struct {
	engine *Engine
	store  FeedbackStore
	logger *slog.Logger
}

// NewFeedbackProcessor creates a feedback processor.
func NewFeedbackProcessor(engine *Engine, store FeedbackStore, logger *slog.Logger) *FeedbackProcessor {
	return &FeedbackProcessor{engine: engine, store: store, logger: logger}
}

// ProcessOutcome updates the sender's reputation based on the outcome.
// Positive outcomes produce linear gain; negative outcomes produce convex loss.
// The feedback event is recorded idempotently.
func (f *FeedbackProcessor) ProcessOutcome(ctx context.Context, outcome FeedbackOutcome) error {
	// Build composite key from sender identity.
	key := CompositeKey{
		SenderDomain:    outcome.SenderDomain,
		DKIMFingerprint: outcome.DKIMFingerprint,
	}

	// Calculate delta based on outcome type.
	delta := f.calculateDelta(ctx, outcome.OutcomeType, key)

	if delta == 0 {
		return nil
	}

	// Record feedback event (idempotent on message_id + outcome_type).
	_, err := f.store.InsertFeedbackEvent(ctx, db.InsertFeedbackEventParams{
		MessageID:       outcome.MessageID,
		OutcomeType:     string(outcome.OutcomeType),
		SenderAddress:   outcome.SenderAddress,
		SenderDomain:    outcome.SenderDomain,
		DkimFingerprint: pgtype.Text{String: outcome.DKIMFingerprint, Valid: outcome.DKIMFingerprint != ""},
		MailboxID:       outcome.MailboxID,
		ScoreDelta:      delta,
		Source:          outcome.Source,
	})
	if err != nil {
		f.logger.Warn("failed to record feedback event", "error", err, "message_id", outcome.MessageID)
		// Continue — score update is more important than event recording.
	}

	if err := f.engine.UpdateScore(ctx, key, delta); err != nil {
		f.logger.Error("failed to update score", "error", err,
			"sender", outcome.SenderAddress, "delta", delta)
		return err
	}

	f.logger.Info("feedback processed",
		"sender", outcome.SenderAddress,
		"outcome", outcome.OutcomeType,
		"delta", delta)
	return nil
}

// calculateDelta determines the score change for a given outcome.
func (f *FeedbackProcessor) calculateDelta(ctx context.Context, outcomeType OutcomeType, key CompositeKey) float64 {
	switch outcomeType {
	case OutcomeDelivered:
		return LinearGain(QualityDelivered)
	case OutcomeRead:
		return LinearGain(QualityRead)
	case OutcomeReplied:
		return LinearGain(QualityAllowlisted)
	case OutcomeRuleBlocked:
		score := f.currentScore(ctx, key)
		return -ConvexLoss(score, SeverityMinor)
	case OutcomeFiltered:
		score := f.currentScore(ctx, key)
		return -ConvexLoss(score, SeverityModerate)
	case OutcomeUserSpam:
		score := f.currentScore(ctx, key)
		return -ConvexLoss(score, SeveritySevere)
	case OutcomeUserBlocked:
		score := f.currentScore(ctx, key)
		return -ConvexLoss(score, SeverityCritical)
	default:
		f.logger.Warn("unknown outcome type", "type", outcomeType)
		return 0
	}
}

// currentScore resolves the current score, defaulting to Neutral on error.
func (f *FeedbackProcessor) currentScore(ctx context.Context, key CompositeKey) float64 {
	score, err := f.engine.ResolveScore(ctx, key)
	if err != nil {
		return Neutral
	}
	return score
}
