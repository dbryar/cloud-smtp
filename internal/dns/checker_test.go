package dns

import (
	"context"
	"errors"
	"net"
	"testing"
)

// mockResolver implements Resolver for testing.
type mockResolver struct {
	mxRecords  []*net.MX
	mxErr      error
	txtRecords map[string][]string
	txtErr     error
}

func (m *mockResolver) LookupMX(_ context.Context, _ string) ([]*net.MX, error) {
	return m.mxRecords, m.mxErr
}

func (m *mockResolver) LookupTXT(_ context.Context, name string) ([]string, error) {
	if m.txtErr != nil {
		return nil, m.txtErr
	}
	records, ok := m.txtRecords[name]
	if !ok {
		return nil, errors.New("no such host")
	}
	return records, nil
}

func TestCheckMX_Pass(t *testing.T) {
	resolver := &mockResolver{
		mxRecords: []*net.MX{
			{Host: "mx1.example.com.", Pref: 10},
			{Host: "mx2.example.com.", Pref: 20},
		},
	}
	c := NewChecker(resolver)
	result := c.CheckMX("example.com")

	if !result.Pass {
		t.Fatal("expected CheckMX to pass")
	}
	if len(result.Records) != 2 {
		t.Fatalf("expected 2 records, got %d", len(result.Records))
	}
	if result.Error != "" {
		t.Fatalf("unexpected error: %s", result.Error)
	}
}

func TestCheckMX_NoRecords(t *testing.T) {
	resolver := &mockResolver{
		mxRecords: []*net.MX{},
	}
	c := NewChecker(resolver)
	result := c.CheckMX("example.com")

	if result.Pass {
		t.Fatal("expected CheckMX to fail with no records")
	}
}

func TestCheckMX_Error(t *testing.T) {
	resolver := &mockResolver{
		mxErr: errors.New("lookup failed"),
	}
	c := NewChecker(resolver)
	result := c.CheckMX("example.com")

	if result.Pass {
		t.Fatal("expected CheckMX to fail on error")
	}
	if result.Error == "" {
		t.Fatal("expected error message")
	}
}

func TestCheckSPF_Pass(t *testing.T) {
	resolver := &mockResolver{
		txtRecords: map[string][]string{
			"example.com": {
				"v=spf1 include:_spf.google.com ~all",
				"some-other-record",
			},
		},
	}
	c := NewChecker(resolver)
	result := c.CheckSPF("example.com")

	if !result.Pass {
		t.Fatal("expected CheckSPF to pass")
	}
	if len(result.Records) != 1 {
		t.Fatalf("expected 1 matched record, got %d", len(result.Records))
	}
}

func TestCheckSPF_NoSPFRecord(t *testing.T) {
	resolver := &mockResolver{
		txtRecords: map[string][]string{
			"example.com": {"google-site-verification=abc123"},
		},
	}
	c := NewChecker(resolver)
	result := c.CheckSPF("example.com")

	if result.Pass {
		t.Fatal("expected CheckSPF to fail without SPF record")
	}
}

func TestCheckSPF_Error(t *testing.T) {
	resolver := &mockResolver{
		txtErr: errors.New("dns timeout"),
	}
	c := NewChecker(resolver)
	result := c.CheckSPF("example.com")

	if result.Pass {
		t.Fatal("expected CheckSPF to fail on error")
	}
	if result.Error == "" {
		t.Fatal("expected error message")
	}
}

func TestCheckDKIM_Pass(t *testing.T) {
	resolver := &mockResolver{
		txtRecords: map[string][]string{
			"mail._domainkey.example.com": {
				"v=DKIM1; k=rsa; p=MIGfMA0GCS...",
			},
		},
	}
	c := NewChecker(resolver)
	result := c.CheckDKIM("example.com", "mail")

	if !result.Pass {
		t.Fatal("expected CheckDKIM to pass")
	}
	if len(result.Records) != 1 {
		t.Fatalf("expected 1 matched record, got %d", len(result.Records))
	}
}

func TestCheckDKIM_NoRecord(t *testing.T) {
	resolver := &mockResolver{
		txtRecords: map[string][]string{},
	}
	c := NewChecker(resolver)
	result := c.CheckDKIM("example.com", "mail")

	if result.Pass {
		t.Fatal("expected CheckDKIM to fail without DKIM record")
	}
}

func TestCheckDKIM_WrongSelector(t *testing.T) {
	resolver := &mockResolver{
		txtRecords: map[string][]string{
			"other._domainkey.example.com": {
				"v=DKIM1; k=rsa; p=MIGfMA0GCS...",
			},
		},
	}
	c := NewChecker(resolver)
	result := c.CheckDKIM("example.com", "mail")

	if result.Pass {
		t.Fatal("expected CheckDKIM to fail with wrong selector")
	}
}

func TestCheckDMARC_Pass(t *testing.T) {
	resolver := &mockResolver{
		txtRecords: map[string][]string{
			"_dmarc.example.com": {
				"v=DMARC1; p=reject; rua=mailto:dmarc@example.com",
			},
		},
	}
	c := NewChecker(resolver)
	result := c.CheckDMARC("example.com")

	if !result.Pass {
		t.Fatal("expected CheckDMARC to pass")
	}
	if len(result.Records) != 1 {
		t.Fatalf("expected 1 matched record, got %d", len(result.Records))
	}
}

func TestCheckDMARC_NoRecord(t *testing.T) {
	resolver := &mockResolver{
		txtRecords: map[string][]string{
			"_dmarc.example.com": {"not-a-dmarc-record"},
		},
	}
	c := NewChecker(resolver)
	result := c.CheckDMARC("example.com")

	if result.Pass {
		t.Fatal("expected CheckDMARC to fail without DMARC record")
	}
}

func TestCheckDMARC_Error(t *testing.T) {
	resolver := &mockResolver{
		txtErr: errors.New("network unreachable"),
	}
	c := NewChecker(resolver)
	result := c.CheckDMARC("example.com")

	if result.Pass {
		t.Fatal("expected CheckDMARC to fail on error")
	}
	if result.Error == "" {
		t.Fatal("expected error message")
	}
}

func TestRequiredRecords(t *testing.T) {
	records := RequiredRecords("example.com", "mail", "mx.mailprovider.com", "mailprovider.com")

	if len(records) != 4 {
		t.Fatalf("expected 4 required records, got %d", len(records))
	}

	// MX record
	mx := records[0]
	if mx.Type != "MX" {
		t.Errorf("expected MX type, got %s", mx.Type)
	}
	if mx.Host != "example.com" {
		t.Errorf("expected host example.com, got %s", mx.Host)
	}
	if mx.Value != "mx.mailprovider.com" {
		t.Errorf("expected value mx.mailprovider.com, got %s", mx.Value)
	}
	if mx.Priority != 10 {
		t.Errorf("expected priority 10, got %d", mx.Priority)
	}

	// SPF record
	spf := records[1]
	if spf.Type != "TXT" {
		t.Errorf("expected TXT type, got %s", spf.Type)
	}
	if spf.Host != "example.com" {
		t.Errorf("expected host example.com, got %s", spf.Host)
	}
	if spf.Value != "v=spf1 include:mailprovider.com ~all" {
		t.Errorf("unexpected SPF value: %s", spf.Value)
	}

	// DKIM record
	dkim := records[2]
	if dkim.Type != "TXT" {
		t.Errorf("expected TXT type, got %s", dkim.Type)
	}
	if dkim.Host != "mail._domainkey.example.com" {
		t.Errorf("unexpected DKIM host: %s", dkim.Host)
	}

	// DMARC record
	dmarc := records[3]
	if dmarc.Type != "TXT" {
		t.Errorf("expected TXT type, got %s", dmarc.Type)
	}
	if dmarc.Host != "_dmarc.example.com" {
		t.Errorf("unexpected DMARC host: %s", dmarc.Host)
	}
}

func TestNewChecker_NilResolver(t *testing.T) {
	c := NewChecker(nil)
	if c.resolver == nil {
		t.Fatal("expected default resolver when nil is passed")
	}
}

// Verify Checker implements DNSChecker interface.
var _ DNSChecker = (*Checker)(nil)
