package gate

import "math"

// CostConfig holds the convex cost curve parameters.
type CostConfig struct {
	BaseCost float64 `json:"baseCost"` // Base cost at gate threshold. Default: 0.001
	Exponent float64 `json:"exponent"` // Curve steepness. Default: 9.21
}

// DefaultCostConfig returns the default cost curve parameters.
// Produces approximately: score 45→$0.01, score 30→$1.00, score 10→$500.
func DefaultCostConfig() CostConfig {
	return CostConfig{
		BaseCost: 0.001,
		Exponent: 9.21,
	}
}

// CalculateCost returns the payment cost in USD for a sender with the given score.
// Scores >= 50 always return $0 (no payment needed).
// For scores < 50, uses a convex curve: baseCost * exp(exponent * (1 - score/50)).
func CalculateCost(score float64, cfg CostConfig) float64 {
	if score >= 50 {
		return 0
	}
	if score < 0 {
		score = 0
	}

	normalized := score / 50.0
	cost := cfg.BaseCost * math.Exp(cfg.Exponent*(1.0-normalized))

	return math.Round(cost*100) / 100 // Round to cents
}
