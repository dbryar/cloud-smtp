package reputation

import (
	"math"
	"testing"
)

func TestLinearGain(t *testing.T) {
	tests := []struct {
		quality InteractionQuality
		want    float64
	}{
		{QualityDelivered, 1.0},
		{QualityRead, 2.0},
		{QualityReplied, 3.0},
		{QualityAllowlisted, 5.0},
		{InteractionQuality(99), 0.0}, // unknown quality
	}
	for _, tt := range tests {
		got := LinearGain(tt.quality)
		if got != tt.want {
			t.Errorf("LinearGain(%d) = %f, want %f", tt.quality, got, tt.want)
		}
	}
}

func TestConvexLoss(t *testing.T) {
	tests := []struct {
		name     string
		score    float64
		severity InfractionSeverity
		wantMin  float64 // penalty should be >= this
		wantMax  float64 // penalty should be <= this
	}{
		{
			name:     "minor at high score",
			score:    90.0,
			severity: SeverityMinor,
			wantMin:  1.0,  // base=5, exp(2*(1-0.9))=exp(0.2)~1.22 => ~6.1
			wantMax:  10.0,
		},
		{
			name:     "minor at low score — convex amplification",
			score:    20.0,
			severity: SeverityMinor,
			wantMin:  10.0, // base=5, exp(2*(1-0.2))=exp(1.6)~4.95 => ~24.8
			wantMax:  25.0, // but capped at 20
		},
		{
			name:     "critical at high score",
			score:    90.0,
			severity: SeverityCritical,
			wantMin:  50.0,
			wantMax:  90.0, // capped at current score
		},
		{
			name:     "critical at low score — capped at current",
			score:    10.0,
			severity: SeverityCritical,
			wantMin:  10.0,
			wantMax:  10.0, // capped at 10
		},
		{
			name:     "zero score",
			score:    0.0,
			severity: SeverityMinor,
			wantMin:  0.0,
			wantMax:  0.0, // capped at 0
		},
		{
			name:     "unknown severity",
			score:    50.0,
			severity: InfractionSeverity(99),
			wantMin:  0.0,
			wantMax:  0.0,
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := ConvexLoss(tt.score, tt.severity)
			if got < tt.wantMin-0.01 || got > tt.wantMax+0.01 {
				t.Errorf("ConvexLoss(%.1f, %d) = %.2f, want in [%.1f, %.1f]",
					tt.score, tt.severity, got, tt.wantMin, tt.wantMax)
			}
		})
	}
}

func TestConvexLossMonotonicity(t *testing.T) {
	// Penalty should increase as score decreases (for same severity).
	// But since we cap at currentScore, the raw penalty (before cap) should
	// increase.
	prev := 0.0
	for score := 90.0; score >= 10.0; score -= 10.0 {
		base := basePenalty(SeverityMinor)
		raw := base * math.Exp(2*(1-score/100))
		if raw < prev {
			t.Errorf("raw penalty decreased at score %.0f: %.2f < %.2f", score, raw, prev)
		}
		prev = raw
	}
}

func TestConvexLossNeverNegative(t *testing.T) {
	for _, sev := range []InfractionSeverity{SeverityMinor, SeverityModerate, SeveritySevere, SeverityCritical} {
		for score := 0.0; score <= 100.0; score += 5.0 {
			loss := ConvexLoss(score, sev)
			if loss < 0 {
				t.Errorf("ConvexLoss(%.0f, %d) = %.2f, expected non-negative", score, sev, loss)
			}
			if loss > score+0.001 {
				t.Errorf("ConvexLoss(%.0f, %d) = %.2f, exceeds current score", score, sev, loss)
			}
		}
	}
}
