package gate

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
)

// TokenStatus represents the lifecycle state of a payment token.
type TokenStatus string

const (
	TokenPending  TokenStatus = "pending"
	TokenPaid     TokenStatus = "paid"
	TokenConsumed TokenStatus = "consumed"
	TokenExpired  TokenStatus = "expired"
)

// GenerateTokenHash creates a deterministic token hash from MTA domain,
// sender, and recipient. Uses the MTA's organizational domain (not IP)
// so tokens are stable across multiple outbound IPs.
func GenerateTokenHash(mtaDomain, mailFrom, rcptTo string) string {
	input := fmt.Sprintf("%s||%s||%s", mtaDomain, mailFrom, rcptTo)
	hash := sha256.Sum256([]byte(input))
	return hex.EncodeToString(hash[:])
}
