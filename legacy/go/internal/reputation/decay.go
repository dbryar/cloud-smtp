package reputation

import (
	"math"
	"time"
)

const (
	// Neutral is the score that all reputations decay toward over time.
	Neutral = 50.0

	// BadActorFloor is the score below which bad actors do NOT decay upward.
	// This prevents known-bad senders from rehabilitating through inactivity.
	BadActorFloor = 20.0

	// DefaultHalfLife is the default decay half-life (90 days).
	DefaultHalfLife = 90 * 24 * time.Hour
)

// ApplyDecay computes the effective score after lazy exponential decay toward
// Neutral (50). The formula is:
//
//	effective = 50 + (stored - 50) * 0.5^(elapsed / halfLife)
//
// Special cases:
//   - Scores at or below BadActorFloor (20) do NOT decay upward.
//   - Scores already at Neutral (50) return 50 immediately.
//   - If elapsed is zero or negative, the stored score is returned as-is.
func ApplyDecay(storedScore float64, lastSeen time.Time, halfLife time.Duration) float64 {
	// Already neutral — no change.
	if storedScore == Neutral {
		return Neutral
	}

	// Bad actors below the floor do not decay upward.
	if storedScore <= BadActorFloor {
		return storedScore
	}

	elapsed := time.Since(lastSeen)
	if elapsed <= 0 {
		return storedScore
	}

	ratio := float64(elapsed) / float64(halfLife)
	factor := math.Pow(0.5, ratio)
	effective := Neutral + (storedScore-Neutral)*factor

	return effective
}
