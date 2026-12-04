package trust

import (
	"context"
	"encoding/json"
	"testing"

	"github.com/google/uuid"
)

type mockRuleDB struct {
	rules []*Rule
	hits  map[uuid.UUID]int
}

func newMockRuleDB() *mockRuleDB {
	return &mockRuleDB{hits: make(map[uuid.UUID]int)}
}

func (m *mockRuleDB) ListEnabledRules(_ context.Context, _ *uuid.UUID) ([]*Rule, error) {
	return m.rules, nil
}

func (m *mockRuleDB) IncrementRuleHitCount(_ context.Context, id uuid.UUID) error {
	m.hits[id]++
	return nil
}

func mustJSON(v any) json.RawMessage {
	b, _ := json.Marshal(v)
	return b
}

func TestRuleEngine_FromMatch(t *testing.T) {
	db := newMockRuleDB()
	ruleID := uuid.New()
	db.rules = []*Rule{
		{ID: ruleID, Type: "spam", Action: "block", Priority: 10,
			TriggerJSON: mustJSON(RuleTrigger{FromContains: "spam"})},
	}

	eng := NewRuleEngine(db)
	result, err := eng.Evaluate(context.Background(), &RuleContext{
		FromAddress: "spammer@evil.com",
		FromDomain:  "evil.com",
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.Matched {
		t.Fatal("expected match")
	}
	if result.Action != "block" {
		t.Fatalf("action = %s, want block", result.Action)
	}
	if db.hits[ruleID] != 1 {
		t.Fatal("expected hit count increment")
	}
}

func TestRuleEngine_DomainMatch(t *testing.T) {
	db := newMockRuleDB()
	db.rules = []*Rule{
		{ID: uuid.New(), Type: "allow", Action: "allow", Priority: 10,
			TriggerJSON: mustJSON(RuleTrigger{DomainEquals: "trusted.com"})},
	}

	eng := NewRuleEngine(db)
	result, _ := eng.Evaluate(context.Background(), &RuleContext{
		FromAddress: "alice@trusted.com",
		FromDomain:  "trusted.com",
	})
	if !result.Matched || result.Action != "allow" {
		t.Fatal("expected allow match")
	}
}

func TestRuleEngine_ScoreThreshold(t *testing.T) {
	db := newMockRuleDB()
	threshold := 20.0
	db.rules = []*Rule{
		{ID: uuid.New(), Type: "spam", Action: "quarantine", Priority: 5,
			TriggerJSON: mustJSON(RuleTrigger{ScoreBelow: &threshold})},
	}

	eng := NewRuleEngine(db)
	result, _ := eng.Evaluate(context.Background(), &RuleContext{
		TrustScore: 15,
	})
	if !result.Matched {
		t.Fatal("expected match for low score")
	}
	if result.Action != "quarantine" {
		t.Fatalf("action = %s", result.Action)
	}
}

func TestRuleEngine_ANDLogic(t *testing.T) {
	db := newMockRuleDB()
	threshold := 30.0
	db.rules = []*Rule{
		{ID: uuid.New(), Type: "spam", Action: "block", Priority: 10,
			TriggerJSON: mustJSON(RuleTrigger{
				DomainEquals: "suspicious.com",
				ScoreBelow:   &threshold,
			})},
	}

	eng := NewRuleEngine(db)

	// Both conditions met
	result, _ := eng.Evaluate(context.Background(), &RuleContext{
		FromDomain: "suspicious.com",
		TrustScore: 20,
	})
	if !result.Matched {
		t.Fatal("expected AND match")
	}

	// Only one condition met
	result, _ = eng.Evaluate(context.Background(), &RuleContext{
		FromDomain: "suspicious.com",
		TrustScore: 50,
	})
	if result.Matched {
		t.Fatal("expected no match when only one AND condition met")
	}
}

func TestRuleEngine_ORLogic(t *testing.T) {
	db := newMockRuleDB()
	db.rules = []*Rule{
		{ID: uuid.New(), Type: "spam", Action: "flag", Priority: 5,
			TriggerJSON: mustJSON(RuleTrigger{
				FromContains:    "newsletter",
				SubjectContains: "unsubscribe",
				Logic:           "or",
			})},
	}

	eng := NewRuleEngine(db)
	result, _ := eng.Evaluate(context.Background(), &RuleContext{
		FromAddress: "updates@company.com",
		Subject:     "Click to unsubscribe",
	})
	if !result.Matched {
		t.Fatal("expected OR match")
	}
}

func TestRuleEngine_NoMatch(t *testing.T) {
	db := newMockRuleDB()
	db.rules = []*Rule{
		{ID: uuid.New(), Type: "spam", Action: "block",
			TriggerJSON: mustJSON(RuleTrigger{FromContains: "evil"})},
	}

	eng := NewRuleEngine(db)
	result, _ := eng.Evaluate(context.Background(), &RuleContext{
		FromAddress: "friend@good.com",
	})
	if result.Matched {
		t.Fatal("expected no match")
	}
}

func TestRuleEngine_PriorityOrder(t *testing.T) {
	db := newMockRuleDB()
	db.rules = []*Rule{
		{ID: uuid.New(), Type: "allow", Action: "allow", Priority: 20,
			TriggerJSON: mustJSON(RuleTrigger{DomainEquals: "example.com"})},
		{ID: uuid.New(), Type: "spam", Action: "block", Priority: 10,
			TriggerJSON: mustJSON(RuleTrigger{DomainEquals: "example.com"})},
	}

	eng := NewRuleEngine(db)
	result, _ := eng.Evaluate(context.Background(), &RuleContext{
		FromDomain: "example.com",
	})
	if result.Action != "allow" {
		t.Fatalf("expected higher priority rule (allow), got %s", result.Action)
	}
}
