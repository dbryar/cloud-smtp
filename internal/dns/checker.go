package dns

import (
	"context"
	"fmt"
	"net"
	"strings"
)

// CheckResult holds the outcome of a single DNS check.
type CheckResult struct {
	Pass    bool     `json:"pass"`
	Records []string `json:"records"`
	Error   string   `json:"error,omitempty"`
}

// DNSRecord describes a DNS record that should be configured for a domain.
type DNSRecord struct {
	Type     string `json:"type"`
	Host     string `json:"host"`
	Value    string `json:"value"`
	Priority int    `json:"priority,omitempty"`
}

// Resolver abstracts DNS lookups so the checker is testable.
type Resolver interface {
	LookupMX(ctx context.Context, name string) ([]*net.MX, error)
	LookupTXT(ctx context.Context, name string) ([]string, error)
}

// DNSChecker defines the interface for DNS verification operations.
type DNSChecker interface {
	CheckMX(domain string) CheckResult
	CheckSPF(domain string) CheckResult
	CheckDKIM(domain string, selector string) CheckResult
	CheckDMARC(domain string) CheckResult
}

// Checker implements DNSChecker using a pluggable Resolver.
type Checker struct {
	resolver Resolver
}

// NewChecker creates a Checker with the given Resolver.
// If resolver is nil, net.DefaultResolver is used.
func NewChecker(resolver Resolver) *Checker {
	if resolver == nil {
		resolver = net.DefaultResolver
	}
	return &Checker{resolver: resolver}
}

// CheckMX looks up MX records for the domain. It passes if at least one MX
// record exists.
func (c *Checker) CheckMX(domain string) CheckResult {
	mxRecords, err := c.resolver.LookupMX(context.Background(), domain)
	if err != nil {
		return CheckResult{Pass: false, Error: err.Error()}
	}

	records := make([]string, 0, len(mxRecords))
	for _, mx := range mxRecords {
		records = append(records, fmt.Sprintf("%s %d", mx.Host, mx.Pref))
	}

	return CheckResult{
		Pass:    len(mxRecords) > 0,
		Records: records,
	}
}

// CheckSPF looks up TXT records for the domain and passes if any record starts
// with "v=spf1".
func (c *Checker) CheckSPF(domain string) CheckResult {
	txtRecords, err := c.resolver.LookupTXT(context.Background(), domain)
	if err != nil {
		return CheckResult{Pass: false, Error: err.Error()}
	}

	var matched []string
	for _, txt := range txtRecords {
		if strings.HasPrefix(txt, "v=spf1") {
			matched = append(matched, txt)
		}
	}

	return CheckResult{
		Pass:    len(matched) > 0,
		Records: matched,
	}
}

// CheckDKIM looks up TXT records for {selector}._domainkey.{domain} and passes
// if any record starts with "v=DKIM1".
func (c *Checker) CheckDKIM(domain string, selector string) CheckResult {
	host := fmt.Sprintf("%s._domainkey.%s", selector, domain)
	txtRecords, err := c.resolver.LookupTXT(context.Background(), host)
	if err != nil {
		return CheckResult{Pass: false, Error: err.Error()}
	}

	var matched []string
	for _, txt := range txtRecords {
		if strings.HasPrefix(txt, "v=DKIM1") {
			matched = append(matched, txt)
		}
	}

	return CheckResult{
		Pass:    len(matched) > 0,
		Records: matched,
	}
}

// CheckDMARC looks up TXT records for _dmarc.{domain} and passes if any record
// starts with "v=DMARC1".
func (c *Checker) CheckDMARC(domain string) CheckResult {
	host := fmt.Sprintf("_dmarc.%s", domain)
	txtRecords, err := c.resolver.LookupTXT(context.Background(), host)
	if err != nil {
		return CheckResult{Pass: false, Error: err.Error()}
	}

	var matched []string
	for _, txt := range txtRecords {
		if strings.HasPrefix(txt, "v=DMARC1") {
			matched = append(matched, txt)
		}
	}

	return CheckResult{
		Pass:    len(matched) > 0,
		Records: matched,
	}
}

// RequiredRecords returns the DNS records that must be configured for a domain
// to send and receive mail correctly.
func RequiredRecords(domain, selector, mxHost, spfInclude string) []DNSRecord {
	return []DNSRecord{
		{
			Type:     "MX",
			Host:     domain,
			Value:    mxHost,
			Priority: 10,
		},
		{
			Type:  "TXT",
			Host:  domain,
			Value: fmt.Sprintf("v=spf1 include:%s ~all", spfInclude),
		},
		{
			Type:  "TXT",
			Host:  fmt.Sprintf("%s._domainkey.%s", selector, domain),
			Value: "v=DKIM1; k=rsa; p=REPLACE_WITH_PUBLIC_KEY",
		},
		{
			Type:  "TXT",
			Host:  fmt.Sprintf("_dmarc.%s", domain),
			Value: "v=DMARC1; p=quarantine; rua=mailto:dmarc@" + domain,
		},
	}
}
