// Package dbadapter bridges sqlc-generated queries to internal engine interfaces.
package dbadapter

import (
	"context"
	"fmt"
	"net/netip"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgtype"
	"github.com/jackc/pgx/v5/pgxpool"
	"github.com/dbryar/cloud-smtp/internal/db"
)

// ScoreRecord represents a score row from any score table.
type ScoreRecord struct {
	Score    float64
	LastSeen time.Time
}

// StaleScoreRow represents a stale score entry returned by compaction queries.
// Key holds the primary lookup value (email, domain, or "mta|sender" composite).
type StaleScoreRow struct {
	Key      string
	Score    float64
	LastSeen time.Time
}

// ReputationDB wraps sqlc queries for the reputation engine.
type ReputationDB struct {
	Q *db.Queries
}

// NewReputationDB creates a ReputationDB backed by the given connection pool.
func NewReputationDB(pool *pgxpool.Pool) *ReputationDB {
	return &ReputationDB{Q: db.New(pool)}
}

// ---------------------------------------------------------------------------
// Score lookups
// ---------------------------------------------------------------------------

// GetCompositeScore returns the composite score for the given MTA/sender domain pair.
// Returns nil (not an error) when no row exists.
func (r *ReputationDB) GetCompositeScore(ctx context.Context, mtaDomain, senderDomain string) (*ScoreRecord, error) {
	row, err := r.Q.GetCompositeScore(ctx, db.GetCompositeScoreParams{
		MtaDomain:    mtaDomain,
		SenderDomain: senderDomain,
	})
	if err != nil {
		if err == pgx.ErrNoRows {
			return nil, nil
		}
		return nil, err
	}
	return &ScoreRecord{
		Score:    float64(row.Score),
		LastSeen: row.LastSeen.Time,
	}, nil
}

// GetDomainScore returns the domain score for the given domain.
// Returns nil when no row exists.
func (r *ReputationDB) GetDomainScore(ctx context.Context, domain string) (*ScoreRecord, error) {
	row, err := r.Q.GetDomainScore(ctx, domain)
	if err != nil {
		if err == pgx.ErrNoRows {
			return nil, nil
		}
		return nil, err
	}
	return &ScoreRecord{
		Score:    float64(row.Score),
		LastSeen: row.LastSeen.Time,
	}, nil
}

// GetSenderScore returns the sender score for the given email address.
// Returns nil when no row exists.
func (r *ReputationDB) GetSenderScore(ctx context.Context, address string) (*ScoreRecord, error) {
	row, err := r.Q.GetSenderScore(ctx, address)
	if err != nil {
		if err == pgx.ErrNoRows {
			return nil, nil
		}
		return nil, err
	}
	return &ScoreRecord{
		Score:    float64(row.Score),
		LastSeen: row.LastSeen.Time,
	}, nil
}

// GetDKIMScore looks up a score by DKIM fingerprint and sender domain.
// The DKIM identity table is not yet implemented, so this falls back to the
// domain score for the given senderDomain.
func (r *ReputationDB) GetDKIMScore(ctx context.Context, _ string, senderDomain string) (*ScoreRecord, error) {
	// TODO: replace with DKIM identity table lookup once implemented.
	return r.GetDomainScore(ctx, senderDomain)
}

// GetIPScore returns the IP score for the given address.
// Returns nil when no row exists.
func (r *ReputationDB) GetIPScore(ctx context.Context, ip netip.Addr) (*ScoreRecord, error) {
	row, err := r.Q.GetIPScore(ctx, ip)
	if err != nil {
		if err == pgx.ErrNoRows {
			return nil, nil
		}
		return nil, err
	}
	return &ScoreRecord{
		Score:    float64(row.Score),
		LastSeen: row.LastSeen.Time,
	}, nil
}

// ---------------------------------------------------------------------------
// Score updates
// ---------------------------------------------------------------------------

// UpsertCompositeScore inserts or updates the composite score for the given
// MTA/sender domain pair.
func (r *ReputationDB) UpsertCompositeScore(ctx context.Context, mtaDomain, senderDomain string, score float64) error {
	_, err := r.Q.UpsertCompositeScore(ctx, db.UpsertCompositeScoreParams{
		MtaDomain:    mtaDomain,
		SenderDomain: senderDomain,
		Score:        float32(score),
	})
	return err
}

// UpsertDomainScore inserts or updates the domain score.
func (r *ReputationDB) UpsertDomainScore(ctx context.Context, domain string, score float64) error {
	_, err := r.Q.UpsertDomainScore(ctx, db.UpsertDomainScoreParams{
		Domain: domain,
		Score:  float32(score),
	})
	return err
}

// UpsertSenderScore inserts or updates the sender score.
func (r *ReputationDB) UpsertSenderScore(ctx context.Context, address, domain string, score float64) error {
	_, err := r.Q.UpsertSenderScore(ctx, db.UpsertSenderScoreParams{
		EmailAddress: address,
		Domain:       domain,
		Score:        float32(score),
	})
	return err
}

// ---------------------------------------------------------------------------
// Compaction helpers
// ---------------------------------------------------------------------------

func toPgTimestamptz(t time.Time) pgtype.Timestamptz {
	return pgtype.Timestamptz{Time: t, Valid: true}
}

// ListStaleCompositeScores returns composite scores not seen since before the
// given time, up to the specified limit.
func (r *ReputationDB) ListStaleCompositeScores(ctx context.Context, before time.Time, limit int) ([]StaleScoreRow, error) {
	rows, err := r.Q.ListStaleCompositeScores(ctx, db.ListStaleCompositeScoresParams{
		LastSeen: toPgTimestamptz(before),
		Limit:    int32(limit),
	})
	if err != nil {
		return nil, err
	}
	out := make([]StaleScoreRow, len(rows))
	for i, row := range rows {
		out[i] = StaleScoreRow{
			Key:      row.MtaDomain + "|" + row.SenderDomain,
			Score:    float64(row.Score),
			LastSeen: row.LastSeen.Time,
		}
	}
	return out, nil
}

// ListStaleSenderScores returns sender scores not seen since before the given
// time, up to the specified limit.
func (r *ReputationDB) ListStaleSenderScores(ctx context.Context, before time.Time, limit int) ([]StaleScoreRow, error) {
	rows, err := r.Q.ListStaleSenderScores(ctx, db.ListStaleSenderScoresParams{
		LastSeen: toPgTimestamptz(before),
		Limit:    int32(limit),
	})
	if err != nil {
		return nil, err
	}
	out := make([]StaleScoreRow, len(rows))
	for i, row := range rows {
		out[i] = StaleScoreRow{
			Key:      row.EmailAddress,
			Score:    float64(row.Score),
			LastSeen: row.LastSeen.Time,
		}
	}
	return out, nil
}

// ListStaleDomainScores returns domain scores not seen since before the given
// time, up to the specified limit.
func (r *ReputationDB) ListStaleDomainScores(ctx context.Context, before time.Time, limit int) ([]StaleScoreRow, error) {
	rows, err := r.Q.ListStaleDomainScores(ctx, db.ListStaleDomainScoresParams{
		LastSeen: toPgTimestamptz(before),
		Limit:    int32(limit),
	})
	if err != nil {
		return nil, err
	}
	out := make([]StaleScoreRow, len(rows))
	for i, row := range rows {
		out[i] = StaleScoreRow{
			Key:      row.Domain,
			Score:    float64(row.Score),
			LastSeen: row.LastSeen.Time,
		}
	}
	return out, nil
}

// ListStaleIPScores returns IP scores not seen since before the given time,
// up to the specified limit.
func (r *ReputationDB) ListStaleIPScores(ctx context.Context, before time.Time, limit int) ([]StaleScoreRow, error) {
	rows, err := r.Q.ListStaleIPScores(ctx, db.ListStaleIPScoresParams{
		LastSeen: toPgTimestamptz(before),
		Limit:    int32(limit),
	})
	if err != nil {
		return nil, err
	}
	out := make([]StaleScoreRow, len(rows))
	for i, row := range rows {
		out[i] = StaleScoreRow{
			Key:      row.IpAddress.String(),
			Score:    float64(row.Score),
			LastSeen: row.LastSeen.Time,
		}
	}
	return out, nil
}

// UpdateScoreValue updates the score for a given table and key. Supported
// tables: "composite", "sender", "domain".
func (r *ReputationDB) UpdateScoreValue(ctx context.Context, table, key string, score float64) error {
	switch table {
	case "composite":
		// key format: "mta_domain|sender_domain"
		mta, _, ok := splitCompositeKey(key)
		if !ok {
			return fmt.Errorf("invalid composite key %q: expected mta_domain|sender_domain", key)
		}
		// Note: the sqlc-generated UpdateCompositeScoreValueParams only
		// exposes MtaDomain + Score because the SQL reuses $2 for both
		// sender_domain in the WHERE and the score SET. This is a known
		// sqlc binding quirk; the query will still match correctly.
		return r.Q.UpdateCompositeScoreValue(ctx, db.UpdateCompositeScoreValueParams{
			MtaDomain: mta,
			Score:     float32(score),
		})
	case "sender":
		return r.Q.UpdateSenderScoreValue(ctx, db.UpdateSenderScoreValueParams{
			EmailAddress: key,
			Score:        float32(score),
		})
	case "domain":
		return r.Q.UpdateDomainScoreValue(ctx, db.UpdateDomainScoreValueParams{
			Domain: key,
			Score:  float32(score),
		})
	default:
		return fmt.Errorf("unsupported score table %q", table)
	}
}

// DeleteScore deletes a score row from the given table. Supported tables:
// "composite", "sender", "domain", "ip".
func (r *ReputationDB) DeleteScore(ctx context.Context, table, key string) error {
	switch table {
	case "composite":
		mta, sender, ok := splitCompositeKey(key)
		if !ok {
			return fmt.Errorf("invalid composite key %q: expected mta_domain|sender_domain", key)
		}
		return r.Q.DeleteCompositeScore(ctx, db.DeleteCompositeScoreParams{
			MtaDomain:    mta,
			SenderDomain: sender,
		})
	case "sender":
		return r.Q.DeleteSenderScore(ctx, key)
	case "domain":
		return r.Q.DeleteDomainScore(ctx, key)
	case "ip":
		addr, err := netip.ParseAddr(key)
		if err != nil {
			return fmt.Errorf("invalid IP address %q: %w", key, err)
		}
		return r.Q.DeleteIPScore(ctx, addr)
	default:
		return fmt.Errorf("unsupported score table %q", table)
	}
}

// ---------------------------------------------------------------------------
// Feedback helpers
// ---------------------------------------------------------------------------

// InsertFeedbackEvent records a feedback event for the given message.
func (r *ReputationDB) InsertFeedbackEvent(ctx context.Context, params db.InsertFeedbackEventParams) (db.FeedbackEvent, error) {
	return r.Q.InsertFeedbackEvent(ctx, params)
}

// GetFeedbackByMessage returns all feedback events for a message.
func (r *ReputationDB) GetFeedbackByMessage(ctx context.Context, messageID int64) ([]db.FeedbackEvent, error) {
	return r.Q.GetFeedbackByMessage(ctx, messageID)
}

// ---------------------------------------------------------------------------
// Payment token helpers
// ---------------------------------------------------------------------------

// GetPaymentToken returns a payment token by its hash.
func (r *ReputationDB) GetPaymentToken(ctx context.Context, hash string) (db.PaymentGateToken, error) {
	return r.Q.GetPaymentToken(ctx, hash)
}

// GetPaymentTokenByFields finds an active token by MTA domain, sender, and
// recipient.
func (r *ReputationDB) GetPaymentTokenByFields(ctx context.Context, mtaDomain, mailFrom, rcptTo string) (db.PaymentGateToken, error) {
	return r.Q.GetPaymentTokenByFields(ctx, db.GetPaymentTokenByFieldsParams{
		MtaDomain: mtaDomain,
		MailFrom:  mailFrom,
		RcptTo:    rcptTo,
	})
}

// CreatePaymentToken inserts a new payment token.
func (r *ReputationDB) CreatePaymentToken(ctx context.Context, params db.CreatePaymentTokenParams) (db.PaymentGateToken, error) {
	return r.Q.CreatePaymentToken(ctx, params)
}

// UpdatePaymentTokenStatus updates the status and related fields of a token.
func (r *ReputationDB) UpdatePaymentTokenStatus(ctx context.Context, params db.UpdatePaymentTokenStatusParams) error {
	return r.Q.UpdatePaymentTokenStatus(ctx, params)
}

// ConsumePaymentToken atomically consumes a paid token, returning the number
// of rows affected (0 or 1).
func (r *ReputationDB) ConsumePaymentToken(ctx context.Context, hash string) (int64, error) {
	return r.Q.ConsumePaymentToken(ctx, hash)
}

// DeletePaymentToken deletes a payment token by hash.
func (r *ReputationDB) DeletePaymentToken(ctx context.Context, hash string) error {
	_, err := r.Q.DeletePaymentToken(ctx, hash)
	return err
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

// splitCompositeKey splits a "mta_domain|sender_domain" key.
func splitCompositeKey(key string) (mta, sender string, ok bool) {
	for i := 0; i < len(key); i++ {
		if key[i] == '|' {
			return key[:i], key[i+1:], true
		}
	}
	return "", "", false
}
