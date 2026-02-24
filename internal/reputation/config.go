package reputation

import (
	"os"
	"strconv"
	"time"
)

// LoadConfigFromEnv reads reputation engine configuration from environment variables.
func LoadConfigFromEnv() Config {
	cfg := DefaultConfig()

	if v := os.Getenv("MAILLESS_DECAY_HALF_LIFE"); v != "" {
		if d, err := time.ParseDuration(v); err == nil {
			cfg.DecayHalfLife = d
		}
	}

	if v := os.Getenv("MAILLESS_GATE_THRESHOLD"); v != "" {
		if f, err := strconv.ParseFloat(v, 64); err == nil {
			cfg.GateThreshold = f
		}
	}

	if v := os.Getenv("MAILLESS_GATE_REJECT_FLOOR"); v != "" {
		if f, err := strconv.ParseFloat(v, 64); err == nil {
			cfg.RejectFloor = f
		}
	}

	return cfg
}

// IsGateEnabled returns true if the reputation gate should be active.
func IsGateEnabled() bool {
	v := os.Getenv("MAILLESS_GATE_ENABLED")
	return v == "" || v == "true" || v == "1"
}
