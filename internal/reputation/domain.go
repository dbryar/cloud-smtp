package reputation

import (
	"net"
	"strings"
)

// ExtractOrgDomain extracts the organizational domain from a hostname.
// Examples:
//   - mail4.bigcorp.com -> bigcorp.com
//   - o1.ptr1234.mailgun.org -> mailgun.org
//   - [192.168.1.1] -> 192.168.1.1 (IP literal)
//   - bigcorp.com -> bigcorp.com
//   - "" -> ""
func ExtractOrgDomain(hostname string) string {
	if hostname == "" {
		return ""
	}

	// Handle IP literals: [192.168.1.1] -> 192.168.1.1
	if strings.HasPrefix(hostname, "[") {
		return strings.Trim(hostname, "[]")
	}

	// If it's a bare IP address, return as-is
	if net.ParseIP(hostname) != nil {
		return hostname
	}

	// Normalize: lowercase, trim trailing dot
	hostname = strings.ToLower(strings.TrimSuffix(hostname, "."))

	// Split into labels
	labels := strings.Split(hostname, ".")
	if len(labels) <= 2 {
		// Already at org domain level (e.g., bigcorp.com)
		return hostname
	}

	// Heuristic: return last 2 labels as org domain
	// This handles most cases: mail4.bigcorp.com -> bigcorp.com
	// For known multi-part TLDs (co.uk, com.au), return last 3
	tld := labels[len(labels)-1]
	sld := labels[len(labels)-2]

	if isMultiPartTLD(sld, tld) && len(labels) >= 3 {
		return strings.Join(labels[len(labels)-3:], ".")
	}

	return strings.Join(labels[len(labels)-2:], ".")
}

// isMultiPartTLD checks for known multi-part TLDs like co.uk, com.au, etc.
func isMultiPartTLD(sld, tld string) bool {
	multiPart := map[string]bool{
		"co.uk":  true,
		"com.au": true,
		"co.nz":  true,
		"co.za":  true,
		"com.br": true,
		"co.jp":  true,
		"co.kr":  true,
		"com.cn": true,
		"org.uk": true,
		"net.au": true,
		"org.au": true,
	}
	return multiPart[sld+"."+tld]
}

// ExtractDomain extracts the domain part from an email address.
// Example: user@example.com -> example.com
func ExtractDomain(email string) string {
	parts := strings.SplitN(email, "@", 2)
	if len(parts) != 2 {
		return ""
	}
	return strings.ToLower(parts[1])
}
