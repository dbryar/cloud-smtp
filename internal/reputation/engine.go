package reputation

import (
	"context"
	"time"
)

// Config holds tuning parameters for the reputation Engine.
type Config struct {
	DecayHalfLife time.Duration // Default: 90 days
	GateThreshold float64       // Default: 50.0 — scores >= this are accepted
	RejectFloor   float64       // Default: 5.0 — scores < this are rejected
	CacheMaxSize  int           // Default: 100000
	CacheTTL      time.Duration // Default: 5 min
}

// DefaultConfig returns a Config populated with sensible defaults.
func DefaultConfig() Config {
	return Config{
		DecayHalfLife: DefaultHalfLife,
		GateThreshold: 50.0,
		RejectFloor:   5.0,
		CacheMaxSize:  100_000,
		CacheTTL:      5 * time.Minute,
	}
}

// Engine is the main reputation scoring engine. It coordinates the cache,
// database, identity resolver, and decay logic.
type Engine struct {
	db       ReputationStore
	cache    *ReputationCache
	resolver *IdentityResolver
	config   Config
}

// New creates a new Engine with the given store and config.
func New(db ReputationStore, cfg Config) *Engine {
	return &Engine{
		db:       db,
		cache:    NewCache(cfg.CacheMaxSize, cfg.CacheTTL),
		resolver: &IdentityResolver{},
		config:   cfg,
	}
}

// ResolveScore looks up the effective score for the given CompositeKey.
// It checks the cache first, then the database, applies lazy decay, and
// caches the result. Unknown senders get Neutral (50).
func (e *Engine) ResolveScore(ctx context.Context, key CompositeKey) (float64, error) {
	cacheKey := key.String()

	// Check cache first.
	if score, ok := e.cache.Get(cacheKey); ok {
		return score, nil
	}

	// Look up from database based on key stage.
	record, err := e.lookupRecord(ctx, key)
	if err != nil {
		return 0, err
	}

	// No record — first-time sender gets neutral score.
	if record == nil {
		e.cache.Set(cacheKey, Neutral)
		return Neutral, nil
	}

	// Apply lazy decay.
	effective := ApplyDecay(record.Score, record.LastSeen, e.config.DecayHalfLife)

	e.cache.Set(cacheKey, effective)
	return effective, nil
}

// UpdateScore applies a delta to the score for the given CompositeKey.
// It resolves the current score, adds the delta, clamps to [0, 100],
// persists to the database, and invalidates the cache.
func (e *Engine) UpdateScore(ctx context.Context, key CompositeKey, delta float64) error {
	current, err := e.ResolveScore(ctx, key)
	if err != nil {
		return err
	}

	newScore := current + delta
	if newScore > 100 {
		newScore = 100
	}
	if newScore < 0 {
		newScore = 0
	}

	if err := e.persistScore(ctx, key, newScore); err != nil {
		return err
	}

	// Invalidate cache so next read picks up the new value.
	e.cache.Delete(key.String())
	return nil
}

// lookupRecord fetches the raw ScoreRecord from the DB based on key stage.
func (e *Engine) lookupRecord(ctx context.Context, key CompositeKey) (*scoreRecord, error) {
	if key.SenderDomain != "" && key.MTAOrgDomain != "" {
		rec, err := e.db.GetCompositeScore(ctx, key.MTAOrgDomain, key.SenderDomain)
		if err != nil {
			return nil, err
		}
		if rec != nil {
			return &scoreRecord{Score: rec.Score, LastSeen: rec.LastSeen}, nil
		}
	}

	// Fall back to domain score.
	domain := key.SenderDomain
	if domain == "" {
		domain = key.MTAOrgDomain
	}
	if domain != "" {
		rec, err := e.db.GetDomainScore(ctx, domain)
		if err != nil {
			return nil, err
		}
		if rec != nil {
			return &scoreRecord{Score: rec.Score, LastSeen: rec.LastSeen}, nil
		}
	}

	return nil, nil
}

// persistScore writes the score to the appropriate DB table.
func (e *Engine) persistScore(ctx context.Context, key CompositeKey, score float64) error {
	if key.SenderDomain != "" && key.MTAOrgDomain != "" {
		return e.db.UpsertCompositeScore(ctx, key.MTAOrgDomain, key.SenderDomain, score)
	}
	domain := key.SenderDomain
	if domain == "" {
		domain = key.MTAOrgDomain
	}
	if domain != "" {
		return e.db.UpsertDomainScore(ctx, domain, score)
	}
	return nil
}

// FlushCache clears all entries from the reputation cache.
// Useful for testing when scores are updated directly in the database.
func (e *Engine) FlushCache() {
	e.cache.Flush()
}

// scoreRecord is a local mirror to avoid leaking the dbadapter type into
// internal helpers.
type scoreRecord struct {
	Score    float64
	LastSeen time.Time
}
