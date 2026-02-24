package gate

import (
	"math"
	"testing"
)

func TestCalculateCost(t *testing.T) {
	cfg := DefaultCostConfig()

	tests := []struct {
		name     string
		score    float64
		wantZero bool
		wantMin  float64
		wantMax  float64
	}{
		{"score 100 is free", 100, true, 0, 0},
		{"score 50 is free", 50, true, 0, 0},
		{"score 49 is cheap", 49, false, 0, 0.01},
		{"score 45 is near zero", 45, false, 0, 0.01},
		{"score 30 is moderate", 30, false, 0.01, 1.00},
		{"score 10 is expensive", 10, false, 1.00, 100.0},
		{"score 0 is very expensive", 0, false, 5.0, 50.0},
		{"negative score clamps to 0", -10, false, 5.0, 50.0},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			cost := CalculateCost(tt.score, cfg)
			if tt.wantZero {
				if cost != 0 {
					t.Errorf("CalculateCost(%v) = %v, want 0", tt.score, cost)
				}
				return
			}
			if cost < tt.wantMin || cost > tt.wantMax {
				t.Errorf("CalculateCost(%v) = %v, want [%v, %v]", tt.score, cost, tt.wantMin, tt.wantMax)
			}
		})
	}
}

func TestCalculateCost_Monotonic(t *testing.T) {
	cfg := DefaultCostConfig()
	prev := CalculateCost(49, cfg)
	for score := 48.0; score >= 0; score-- {
		cost := CalculateCost(score, cfg)
		if cost < prev {
			t.Errorf("cost not monotonically increasing: score %v cost %v < score %v cost %v",
				score, cost, score+1, prev)
		}
		prev = cost
	}
}

func TestCalculateCost_RoundedToCents(t *testing.T) {
	cfg := DefaultCostConfig()
	for score := 0.0; score < 50; score += 5 {
		cost := CalculateCost(score, cfg)
		rounded := math.Round(cost*100) / 100
		if cost != rounded {
			t.Errorf("score %v: cost %v not rounded to cents", score, cost)
		}
	}
}
