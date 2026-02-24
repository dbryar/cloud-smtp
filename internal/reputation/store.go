package reputation

import (
	"context"

	"github.com/dbryar/cloud-smtp/internal/dbadapter"
)

// ReputationStore is the interface the Engine needs from the database layer.
// It exists primarily to allow testing with mock implementations.
type ReputationStore interface {
	GetCompositeScore(ctx context.Context, mtaDomain, senderDomain string) (*dbadapter.ScoreRecord, error)
	GetDomainScore(ctx context.Context, domain string) (*dbadapter.ScoreRecord, error)
	GetSenderScore(ctx context.Context, address string) (*dbadapter.ScoreRecord, error)
	UpsertCompositeScore(ctx context.Context, mtaDomain, senderDomain string, score float64) error
	UpsertDomainScore(ctx context.Context, domain string, score float64) error
}
