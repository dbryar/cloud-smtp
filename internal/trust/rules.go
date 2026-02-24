package trust

import (
	"context"
	"encoding/json"
	"strings"

	"github.com/google/uuid"
)

// RuleDB is the database interface for rules.
type RuleDB interface {
	ListEnabledRules(ctx context.Context, mailboxID *uuid.UUID) ([]*Rule, error)
	IncrementRuleHitCount(ctx context.Context, ruleID uuid.UUID) error
}

// Rule represents a trust rule from the database.
type Rule struct {
	ID           uuid.UUID
	MailboxID    *uuid.UUID
	Type         string // spam, allow, custom
	Name         string
	TriggerJSON  json.RawMessage
	Action       string // block, quarantine, tag, allow, flag
	ActionParams json.RawMessage
	Priority     int
}

// RuleTrigger defines match conditions for a rule.
type RuleTrigger struct {
	FromContains    string   `json:"from_contains,omitempty"`
	DomainEquals    string   `json:"domain_equals,omitempty"`
	SubjectContains string   `json:"subject_contains,omitempty"`
	HeaderContains  []string `json:"header_contains,omitempty"`
	ScoreBelow      *float64 `json:"score_below,omitempty"`
	ScoreAbove      *float64 `json:"score_above,omitempty"`
	Logic           string   `json:"logic,omitempty"` // "and" (default) or "or"
}

// RuleResult is the outcome of rule evaluation.
type RuleResult struct {
	Matched bool
	Action  string
	Rule    *Rule
}

// RuleEngine evaluates rules against inbound messages.
type RuleEngine struct {
	db RuleDB
}

// NewRuleEngine creates a rule engine.
func NewRuleEngine(db RuleDB) *RuleEngine {
	return &RuleEngine{db: db}
}

// RuleContext carries data for rule matching.
type RuleContext struct {
	FromAddress string
	FromDomain  string
	Subject     string
	TrustScore  float64
	MailboxID   *uuid.UUID
}

// Evaluate checks all enabled rules and returns the first match (highest priority).
func (e *RuleEngine) Evaluate(ctx context.Context, rc *RuleContext) (*RuleResult, error) {
	rules, err := e.db.ListEnabledRules(ctx, rc.MailboxID)
	if err != nil {
		return nil, err
	}

	for _, rule := range rules {
		var trigger RuleTrigger
		if err := json.Unmarshal(rule.TriggerJSON, &trigger); err != nil {
			continue
		}

		if matchesTrigger(rc, &trigger) {
			_ = e.db.IncrementRuleHitCount(ctx, rule.ID)
			return &RuleResult{
				Matched: true,
				Action:  rule.Action,
				Rule:    rule,
			}, nil
		}
	}

	return &RuleResult{Matched: false}, nil
}

func matchesTrigger(rc *RuleContext, t *RuleTrigger) bool {
	isOR := strings.EqualFold(t.Logic, "or")

	conditions := []bool{}

	if t.FromContains != "" {
		conditions = append(conditions, strings.Contains(strings.ToLower(rc.FromAddress), strings.ToLower(t.FromContains)))
	}
	if t.DomainEquals != "" {
		conditions = append(conditions, strings.EqualFold(rc.FromDomain, t.DomainEquals))
	}
	if t.SubjectContains != "" {
		conditions = append(conditions, strings.Contains(strings.ToLower(rc.Subject), strings.ToLower(t.SubjectContains)))
	}
	if t.ScoreBelow != nil {
		conditions = append(conditions, rc.TrustScore < *t.ScoreBelow)
	}
	if t.ScoreAbove != nil {
		conditions = append(conditions, rc.TrustScore > *t.ScoreAbove)
	}

	if len(conditions) == 0 {
		return false
	}

	if isOR {
		for _, c := range conditions {
			if c {
				return true
			}
		}
		return false
	}

	// AND (default)
	for _, c := range conditions {
		if !c {
			return false
		}
	}
	return true
}
