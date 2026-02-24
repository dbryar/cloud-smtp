package reputation

import (
	"context"
	"log/slog"
	"math"
	"time"

	"github.com/dbryar/cloud-smtp/internal/dbadapter"
)

// CompactionConfig configures the compaction job.
type CompactionConfig struct {
	BatchSize     int           // Default: 1000
	StaleAfter    time.Duration // Process rows not seen for this long. Default: 30 days
	PruneEpsilon  float64       // Prune scores within this of neutral. Default: 0.5
	DecayHalfLife time.Duration // Half-life for decay calculation. Default: 90 days
}

// DefaultCompactionConfig returns sensible defaults for the compaction job.
func DefaultCompactionConfig() CompactionConfig {
	return CompactionConfig{
		BatchSize:     1000,
		StaleAfter:    30 * 24 * time.Hour,
		PruneEpsilon:  0.5,
		DecayHalfLife: DefaultHalfLife,
	}
}

// CompactionStore is the DB interface needed by the compaction job.
type CompactionStore interface {
	ListStaleCompositeScores(ctx context.Context, before time.Time, limit int) ([]dbadapter.StaleScoreRow, error)
	ListStaleSenderScores(ctx context.Context, before time.Time, limit int) ([]dbadapter.StaleScoreRow, error)
	ListStaleDomainScores(ctx context.Context, before time.Time, limit int) ([]dbadapter.StaleScoreRow, error)
	ListStaleIPScores(ctx context.Context, before time.Time, limit int) ([]dbadapter.StaleScoreRow, error)
	UpdateScoreValue(ctx context.Context, table, key string, score float64) error
	DeleteScore(ctx context.Context, table, key string) error
}

// CompactionJob materializes lazy decay and prunes near-neutral scores.
type CompactionJob struct {
	store  CompactionStore
	config CompactionConfig
	logger *slog.Logger
}

// NewCompactionJob creates a new compaction job with the given store, config,
// and logger.
func NewCompactionJob(store CompactionStore, cfg CompactionConfig, logger *slog.Logger) *CompactionJob {
	return &CompactionJob{
		store:  store,
		config: cfg,
		logger: logger,
	}
}

// tableSpec describes how to list and process one score table.
type tableSpec struct {
	name       string
	listStale  func(ctx context.Context, before time.Time, limit int) ([]dbadapter.StaleScoreRow, error)
	canUpdate  bool // false for "ip" which has no UpdateScoreValue support
}

// Run processes all score tables. Returns total materialized and pruned counts.
func (j *CompactionJob) Run(ctx context.Context) (materialized, pruned int, err error) {
	tables := []tableSpec{
		{name: "composite", listStale: j.store.ListStaleCompositeScores, canUpdate: true},
		{name: "sender", listStale: j.store.ListStaleSenderScores, canUpdate: true},
		{name: "domain", listStale: j.store.ListStaleDomainScores, canUpdate: true},
		{name: "ip", listStale: j.store.ListStaleIPScores, canUpdate: false},
	}

	before := time.Now().Add(-j.config.StaleAfter)

	for _, tbl := range tables {
		if err := ctx.Err(); err != nil {
			return materialized, pruned, err
		}

		m, p, tErr := j.processTable(ctx, tbl, before)
		materialized += m
		pruned += p
		if tErr != nil {
			return materialized, pruned, tErr
		}
	}

	j.logger.Info("compaction complete",
		slog.Int("materialized", materialized),
		slog.Int("pruned", pruned),
	)
	return materialized, pruned, nil
}

// processTable processes a single score table in batches until no more stale
// rows remain.
func (j *CompactionJob) processTable(ctx context.Context, tbl tableSpec, before time.Time) (materialized, pruned int, err error) {
	for {
		if err := ctx.Err(); err != nil {
			return materialized, pruned, err
		}

		rows, listErr := tbl.listStale(ctx, before, j.config.BatchSize)
		if listErr != nil {
			return materialized, pruned, listErr
		}
		if len(rows) == 0 {
			return materialized, pruned, nil
		}

		for _, row := range rows {
			if err := ctx.Err(); err != nil {
				return materialized, pruned, err
			}

			effective := ApplyDecay(row.Score, row.LastSeen, j.config.DecayHalfLife)

			// Prune if effective score is near neutral.
			if math.Abs(effective-Neutral) < j.config.PruneEpsilon {
				if delErr := j.store.DeleteScore(ctx, tbl.name, row.Key); delErr != nil {
					return materialized, pruned, delErr
				}
				pruned++
				continue
			}

			// Materialize if decayed value differs from stored value.
			if effective != row.Score && tbl.canUpdate {
				if updErr := j.store.UpdateScoreValue(ctx, tbl.name, row.Key, effective); updErr != nil {
					return materialized, pruned, updErr
				}
				materialized++
			}
		}

		// If we got fewer rows than the batch size, we're done with this table.
		if len(rows) < j.config.BatchSize {
			return materialized, pruned, nil
		}
	}
}
