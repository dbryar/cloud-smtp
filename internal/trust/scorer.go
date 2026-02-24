// Package trust implements the trust scoring engine.
package trust

import (
	"context"
	"net"

	"github.com/google/uuid"
)

// TrustDB is the database interface for trust lookups.
type TrustDB interface {
	GetSenderScore(ctx context.Context, email string) (float64, error)
	GetDomainScore(ctx context.Context, domain string) (float64, error)
	GetIPScore(ctx context.Context, ip net.IP) (float64, error)
	IsUserBlocked(ctx context.Context, email string) (bool, error)
	IsUserAllowed(ctx context.Context, email string) (bool, error)
}

// Level represents the trust classification.
type Level string

const (
	LevelVerified    Level = "verified"    // 80-100
	LevelTrusted     Level = "trusted"     // 60-79
	LevelNeutral     Level = "neutral"     // 40-59
	LevelSuspicious  Level = "suspicious"  // 20-39
	LevelBlocked     Level = "blocked"     // 0-19
)

// Signal is a weighted component of the trust score.
type Signal struct {
	Name   string  `json:"name"`
	Weight float64 `json:"weight"`
	Value  float64 `json:"value"`
	Reason string  `json:"reason"`
}

// Score is the result of trust scoring.
type Score struct {
	Score   float64  `json:"score"`
	Level   Level    `json:"level"`
	Signals []Signal `json:"signals"`
}

// InboundContext carries the data needed for scoring.
type InboundContext struct {
	MailboxID   uuid.UUID
	RemoteIP    net.IP
	FromAddress string
	FromDomain  string
	SPFResult   string
	DKIMResult  string
	DMARCResult string
}

// Scorer calculates trust scores using 5 weighted signals.
type Scorer struct {
	db TrustDB
}

// NewScorer creates a trust scorer.
func NewScorer(db TrustDB) *Scorer {
	return &Scorer{db: db}
}

// Calculate computes the trust score for an inbound message.
func (s *Scorer) Calculate(ctx context.Context, msg *InboundContext) (*Score, error) {
	// Check user overrides first
	blocked, _ := s.db.IsUserBlocked(ctx, msg.FromAddress)
	if blocked {
		return &Score{Score: 0, Level: LevelBlocked, Signals: []Signal{
			{Name: "user_override", Weight: 1.0, Value: 0, Reason: "sender blocked by user"},
		}}, nil
	}

	allowed, _ := s.db.IsUserAllowed(ctx, msg.FromAddress)
	if allowed {
		return &Score{Score: 100, Level: LevelVerified, Signals: []Signal{
			{Name: "user_override", Weight: 1.0, Value: 100, Reason: "sender allowed by user"},
		}}, nil
	}

	var signals []Signal

	// 1. IP reputation (20%)
	ipScore, _ := s.db.GetIPScore(ctx, msg.RemoteIP)
	signals = append(signals, Signal{Name: "ip_reputation", Weight: 0.20, Value: ipScore})

	// 2. Domain reputation (25%)
	domainScore, _ := s.db.GetDomainScore(ctx, msg.FromDomain)
	signals = append(signals, Signal{Name: "domain_reputation", Weight: 0.25, Value: domainScore})

	// 3. Authentication (25%)
	authScore := calculateAuthScore(msg.SPFResult, msg.DKIMResult, msg.DMARCResult)
	signals = append(signals, Signal{Name: "authentication", Weight: 0.25, Value: authScore})

	// 4. Sender history (20%)
	senderScore, _ := s.db.GetSenderScore(ctx, msg.FromAddress)
	signals = append(signals, Signal{Name: "sender_history", Weight: 0.20, Value: senderScore})

	// 5. User override (10%) - neutral (50) since no explicit override
	signals = append(signals, Signal{Name: "user_override", Weight: 0.10, Value: 50})

	// Weighted average
	var total float64
	for _, sig := range signals {
		total += sig.Weight * sig.Value
	}

	return &Score{
		Score:   total,
		Level:   scoreToLevel(total),
		Signals: signals,
	}, nil
}

func calculateAuthScore(spf, dkim, dmarc string) float64 {
	var score float64
	if spf == "pass" {
		score += 33
	}
	if dkim == "pass" {
		score += 33
	}
	if dmarc == "pass" {
		score += 34
	}
	return score
}

func scoreToLevel(score float64) Level {
	switch {
	case score >= 80:
		return LevelVerified
	case score >= 60:
		return LevelTrusted
	case score >= 40:
		return LevelNeutral
	case score >= 20:
		return LevelSuspicious
	default:
		return LevelBlocked
	}
}
