// Package dbadapter bridges sqlc-generated queries to internal engine interfaces.
package dbadapter

import (
	"context"
	"net"
	"net/netip"

	"github.com/jackc/pgx/v5"
	"github.com/dbryar/cloud-smtp/internal/db"
)

// TrustDB adapts sqlc queries to the trust.TrustDB interface.
type TrustDB struct {
	Q *db.Queries
}

func (t *TrustDB) GetSenderScore(ctx context.Context, email string) (float64, error) {
	row, err := t.Q.GetSenderScore(ctx, email)
	if err != nil {
		if err == pgx.ErrNoRows {
			return 50, nil // neutral default for unknown senders
		}
		return 0, err
	}
	return float64(row.Score), nil
}

func (t *TrustDB) GetDomainScore(ctx context.Context, domain string) (float64, error) {
	row, err := t.Q.GetDomainScore(ctx, domain)
	if err != nil {
		if err == pgx.ErrNoRows {
			return 50, nil
		}
		return 0, err
	}
	return float64(row.Score), nil
}

func (t *TrustDB) GetIPScore(ctx context.Context, ip net.IP) (float64, error) {
	addr, ok := netip.AddrFromSlice(ip)
	if !ok {
		return 50, nil
	}
	row, err := t.Q.GetIPScore(ctx, addr)
	if err != nil {
		if err == pgx.ErrNoRows {
			return 50, nil
		}
		return 0, err
	}
	return float64(row.Score), nil
}

func (t *TrustDB) IsUserBlocked(ctx context.Context, email string) (bool, error) {
	row, err := t.Q.GetSenderScore(ctx, email)
	if err != nil {
		if err == pgx.ErrNoRows {
			return false, nil
		}
		return false, err
	}
	return row.UserBlocked, nil
}

func (t *TrustDB) IsUserAllowed(ctx context.Context, email string) (bool, error) {
	row, err := t.Q.GetSenderScore(ctx, email)
	if err != nil {
		if err == pgx.ErrNoRows {
			return false, nil
		}
		return false, err
	}
	return row.UserAllowed, nil
}
