package reputation

import "math"

// ---------------------------------------------------------------------------
// Interaction quality — positive reputation signals
// ---------------------------------------------------------------------------

// InteractionQuality represents a positive interaction with a sender.
type InteractionQuality int

const (
	QualityDelivered   InteractionQuality = iota // +1
	QualityRead                                   // +2
	QualityReplied                                // +3
	QualityAllowlisted                            // +5
)

// LinearGain returns the flat score increase for a positive interaction.
// Gains are deliberately small and linear to reward sustained good behaviour.
func LinearGain(quality InteractionQuality) float64 {
	switch quality {
	case QualityDelivered:
		return 1.0
	case QualityRead:
		return 2.0
	case QualityReplied:
		return 3.0
	case QualityAllowlisted:
		return 5.0
	default:
		return 0.0
	}
}

// ---------------------------------------------------------------------------
// Infraction severity — negative reputation signals
// ---------------------------------------------------------------------------

// InfractionSeverity represents how severe a negative event is.
type InfractionSeverity int

const (
	SeverityMinor    InfractionSeverity = iota // -5 base
	SeverityModerate                            // -10 base
	SeveritySevere                              // -20 base
	SeverityCritical                            // -50 base
)

// basePenalty returns the base penalty for a severity level.
func basePenalty(severity InfractionSeverity) float64 {
	switch severity {
	case SeverityMinor:
		return 5.0
	case SeverityModerate:
		return 10.0
	case SeveritySevere:
		return 20.0
	case SeverityCritical:
		return 50.0
	default:
		return 0.0
	}
}

// ConvexLoss computes the penalty for a negative interaction. The penalty
// grows convexly as the current score decreases:
//
//	penalty = base * exp(2 * (1 - score/100))
//
// The result is capped so that the score cannot go below zero.
// The returned value is always non-negative; callers should subtract it.
func ConvexLoss(currentScore float64, severity InfractionSeverity) float64 {
	base := basePenalty(severity)
	if base == 0 {
		return 0
	}

	penalty := base * math.Exp(2*(1-currentScore/100))

	// Cap so score doesn't go below zero.
	if penalty > currentScore {
		penalty = currentScore
	}

	return penalty
}
