package reputation

import (
	"math"
	"testing"
	"time"
)

func TestApplyDecay(t *testing.T) {
	halfLife := 90 * 24 * time.Hour // 90 days

	tests := []struct {
		name     string
		score    float64
		elapsed  time.Duration
		wantApprox float64
		tolerance  float64
	}{
		{
			name:       "neutral stays neutral",
			score:      50.0,
			elapsed:    365 * 24 * time.Hour,
			wantApprox: 50.0,
			tolerance:  0.001,
		},
		{
			name:       "high score decays toward 50 after one half-life",
			score:      90.0,
			elapsed:    halfLife,
			wantApprox: 70.0, // 50 + (90-50)*0.5 = 70
			tolerance:  0.1,
		},
		{
			name:       "high score decays toward 50 after two half-lives",
			score:      90.0,
			elapsed:    2 * halfLife,
			wantApprox: 60.0, // 50 + (90-50)*0.25 = 60
			tolerance:  0.1,
		},
		{
			name:       "low score (above floor) decays toward 50",
			score:      30.0,
			elapsed:    halfLife,
			wantApprox: 40.0, // 50 + (30-50)*0.5 = 40
			tolerance:  0.1,
		},
		{
			name:       "bad actor at floor does NOT decay",
			score:      20.0,
			elapsed:    10 * halfLife,
			wantApprox: 20.0,
			tolerance:  0.001,
		},
		{
			name:       "bad actor below floor does NOT decay",
			score:      5.0,
			elapsed:    10 * halfLife,
			wantApprox: 5.0,
			tolerance:  0.001,
		},
		{
			name:       "zero elapsed returns stored score",
			score:      80.0,
			elapsed:    0,
			wantApprox: 80.0,
			tolerance:  0.001,
		},
		{
			name:       "very long elapsed approaches neutral",
			score:      95.0,
			elapsed:    10 * halfLife, // 0.5^10 ~ 0.001
			wantApprox: 50.0,
			tolerance:  0.1,
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			lastSeen := time.Now().Add(-tt.elapsed)
			got := ApplyDecay(tt.score, lastSeen, halfLife)
			if math.Abs(got-tt.wantApprox) > tt.tolerance {
				t.Errorf("ApplyDecay(%v, -%v) = %v, want ~%v (tol %v)",
					tt.score, tt.elapsed, got, tt.wantApprox, tt.tolerance)
			}
		})
	}
}

func TestApplyDecayNegativeElapsed(t *testing.T) {
	// lastSeen in the future — should return stored score.
	future := time.Now().Add(1 * time.Hour)
	got := ApplyDecay(80.0, future, DefaultHalfLife)
	if got != 80.0 {
		t.Errorf("expected 80.0 for future lastSeen, got %f", got)
	}
}
