package dbadapter

import (
	"context"
	"encoding/json"

	"github.com/google/uuid"
	"github.com/jackc/pgx/v5/pgtype"
	"github.com/dbryar/cloud-smtp/internal/db"
	"github.com/dbryar/cloud-smtp/internal/trust"
)

// RuleDB adapts sqlc queries to the trust.RuleDB interface.
type RuleDB struct {
	Q *db.Queries
}

func (r *RuleDB) ListEnabledRules(ctx context.Context, mailboxID *uuid.UUID) ([]*trust.Rule, error) {
	pgMailboxID := pgtypeNullableUUID(mailboxID)
	rows, err := r.Q.ListEnabledRules(ctx, pgMailboxID)
	if err != nil {
		return nil, err
	}

	var rules []*trust.Rule
	for _, row := range rows {
		rule := &trust.Rule{
			ID:           pgtypeToUUID(row.ID),
			Type:         row.Type,
			Name:         row.Name.String,
			TriggerJSON:  json.RawMessage(row.TriggerJson),
			Action:       row.Action,
			ActionParams: json.RawMessage(row.ActionParams),
			Priority:     int(row.Priority),
		}
		if row.MailboxID.Valid {
			mid := pgtypeToUUID(row.MailboxID)
			rule.MailboxID = &mid
		}
		rules = append(rules, rule)
	}
	return rules, nil
}

func (r *RuleDB) IncrementRuleHitCount(ctx context.Context, ruleID uuid.UUID) error {
	return r.Q.IncrementRuleHitCount(ctx, uuidToPgtype(ruleID))
}

func pgtypeNullableUUID(id *uuid.UUID) pgtype.UUID {
	if id == nil || *id == uuid.Nil {
		return pgtype.UUID{}
	}
	return uuidToPgtype(*id)
}
