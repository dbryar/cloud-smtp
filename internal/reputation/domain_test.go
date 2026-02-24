package reputation

import (
	"testing"
)

func TestExtractOrgDomain(t *testing.T) {
	tests := []struct {
		name     string
		hostname string
		want     string
	}{
		{
			name:     "simple domain unchanged",
			hostname: "bigcorp.com",
			want:     "bigcorp.com",
		},
		{
			name:     "subdomain extracted to org domain",
			hostname: "mail4.bigcorp.com",
			want:     "bigcorp.com",
		},
		{
			name:     "deep subdomain extracted to org domain",
			hostname: "o1.ptr1234.mailgun.org",
			want:     "mailgun.org",
		},
		{
			name:     "IP literal brackets stripped",
			hostname: "[192.168.1.1]",
			want:     "192.168.1.1",
		},
		{
			name:     "bare IP returned as-is",
			hostname: "192.168.1.1",
			want:     "192.168.1.1",
		},
		{
			name:     "IPv6 bare address",
			hostname: "::1",
			want:     "::1",
		},
		{
			name:     "IPv6 literal brackets stripped",
			hostname: "[::1]",
			want:     "::1",
		},
		{
			name:     "multi-part TLD co.uk",
			hostname: "mail.example.co.uk",
			want:     "example.co.uk",
		},
		{
			name:     "multi-part TLD com.au",
			hostname: "smtp.company.com.au",
			want:     "company.com.au",
		},
		{
			name:     "multi-part TLD co.jp",
			hostname: "mx.corp.co.jp",
			want:     "corp.co.jp",
		},
		{
			name:     "trailing dot stripped",
			hostname: "mail.example.com.",
			want:     "example.com",
		},
		{
			name:     "empty string returns empty",
			hostname: "",
			want:     "",
		},
		{
			name:     "single label returned as-is",
			hostname: "localhost",
			want:     "localhost",
		},
		{
			name:     "case normalization",
			hostname: "Mail.EXAMPLE.COM",
			want:     "example.com",
		},
		{
			name:     "two labels already at org level",
			hostname: "example.com",
			want:     "example.com",
		},
		{
			name:     "co.uk bare is two labels",
			hostname: "co.uk",
			want:     "co.uk",
		},
		{
			name:     "example.co.uk without subdomain",
			hostname: "example.co.uk",
			want:     "example.co.uk",
		},
		{
			name:     "trailing dot on simple domain",
			hostname: "example.com.",
			want:     "example.com",
		},
		{
			name:     "mixed case with subdomain",
			hostname: "MAIL4.BigCorp.COM",
			want:     "bigcorp.com",
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := ExtractOrgDomain(tt.hostname)
			if got != tt.want {
				t.Errorf("ExtractOrgDomain(%q) = %q, want %q", tt.hostname, got, tt.want)
			}
		})
	}
}

func TestExtractDomain(t *testing.T) {
	tests := []struct {
		name  string
		email string
		want  string
	}{
		{
			name:  "normal email",
			email: "user@example.com",
			want:  "example.com",
		},
		{
			name:  "no at sign returns empty",
			email: "nope",
			want:  "",
		},
		{
			name:  "multiple at signs splits on first",
			email: "a@b@c",
			want:  "b@c",
		},
		{
			name:  "empty string returns empty",
			email: "",
			want:  "",
		},
		{
			name:  "uppercase domain normalized",
			email: "User@EXAMPLE.COM",
			want:  "example.com",
		},
		{
			name:  "only at sign",
			email: "@",
			want:  "",
		},
		{
			name:  "at sign at start",
			email: "@example.com",
			want:  "example.com",
		},
		{
			name:  "at sign at end",
			email: "user@",
			want:  "",
		},
		{
			name:  "subdomain in email",
			email: "user@mail.example.com",
			want:  "mail.example.com",
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got := ExtractDomain(tt.email)
			if got != tt.want {
				t.Errorf("ExtractDomain(%q) = %q, want %q", tt.email, got, tt.want)
			}
		})
	}
}
