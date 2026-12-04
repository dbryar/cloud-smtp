package reputation

import (
	"fmt"
)

// CompositeKey represents a sender identity at a point in the SMTP conversation.
// Pre-DATA: MTA org domain + sender domain. Post-DATA: upgraded to DKIM fingerprint.
type CompositeKey struct {
	MTAOrgDomain    string // Organizational domain from EHLO hostname
	SenderDomain    string // Available after MAIL FROM
	DKIMFingerprint string // Available after DATA (strongest identity)
}

// String returns the canonical key for cache and database lookups.
func (k CompositeKey) String() string {
	if k.DKIMFingerprint != "" {
		return fmt.Sprintf("dkim:%s:%s", k.DKIMFingerprint, k.SenderDomain)
	}
	if k.SenderDomain != "" {
		return fmt.Sprintf("mta+sender:%s:%s", k.MTAOrgDomain, k.SenderDomain)
	}
	if k.MTAOrgDomain != "" {
		return fmt.Sprintf("mta:%s", k.MTAOrgDomain)
	}
	return "unknown"
}

// Stage returns which SMTP stage this key corresponds to.
func (k CompositeKey) Stage() string {
	if k.DKIMFingerprint != "" {
		return "post-data"
	}
	if k.SenderDomain != "" {
		return "rcpt-to"
	}
	if k.MTAOrgDomain != "" {
		return "connect"
	}
	return "unknown"
}

// IdentityResolver builds composite keys from SMTP conversation state.
type IdentityResolver struct{}

// ResolvePreData builds the composite key available at RCPT TO time.
func (r *IdentityResolver) ResolvePreData(ehloHostname, senderDomain string) CompositeKey {
	return CompositeKey{
		MTAOrgDomain: ExtractOrgDomain(ehloHostname),
		SenderDomain: senderDomain,
	}
}

// ResolvePostData upgrades the composite key with DKIM fingerprint.
func (r *IdentityResolver) ResolvePostData(ehloHostname, senderDomain, dkimFingerprint string) CompositeKey {
	return CompositeKey{
		MTAOrgDomain:    ExtractOrgDomain(ehloHostname),
		SenderDomain:    senderDomain,
		DKIMFingerprint: dkimFingerprint,
	}
}
