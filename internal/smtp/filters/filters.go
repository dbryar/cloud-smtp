// Package filters implements SMTP filtering pipeline layers.
package filters

import (
	"context"
	"fmt"
	"net"
	"strings"
	"sync"
	"time"
)

// SessionInfo provides session data for filter checks.
type SessionInfo interface {
	RemoteAddr() string
}

// DNSBLChecker checks IPs against DNS-based blocklists.
type DNSBLChecker struct {
	zones []string
	cache sync.Map // IP -> *cacheEntry
	ttl   time.Duration
}

type cacheEntry struct {
	listed  bool
	checked time.Time
}

// NewDNSBLChecker creates a DNSBL checker with the given zones.
func NewDNSBLChecker(zones []string, cacheTTL time.Duration) *DNSBLChecker {
	return &DNSBLChecker{zones: zones, ttl: cacheTTL}
}

// Check returns true if the IP is listed in any DNSBL.
func (d *DNSBLChecker) Check(ctx context.Context, ip string) (bool, error) {
	if cached, ok := d.cache.Load(ip); ok {
		entry := cached.(*cacheEntry)
		if time.Since(entry.checked) < d.ttl {
			return entry.listed, nil
		}
	}

	parsed := net.ParseIP(ip)
	if parsed == nil {
		return false, fmt.Errorf("invalid IP: %s", ip)
	}

	// Only check IPv4
	ipv4 := parsed.To4()
	if ipv4 == nil {
		return false, nil
	}

	reversed := fmt.Sprintf("%d.%d.%d.%d", ipv4[3], ipv4[2], ipv4[1], ipv4[0])

	for _, zone := range d.zones {
		query := fmt.Sprintf("%s.%s", reversed, zone)
		addrs, err := net.DefaultResolver.LookupHost(ctx, query)
		if err != nil {
			continue // Not listed or DNS error
		}
		if len(addrs) > 0 {
			d.cache.Store(ip, &cacheEntry{listed: true, checked: time.Now()})
			return true, nil
		}
	}

	d.cache.Store(ip, &cacheEntry{listed: false, checked: time.Now()})
	return false, nil
}

// IPRateLimiter limits connections per IP.
type IPRateLimiter struct {
	mu      sync.Mutex
	counts  map[string]*rateBucket
	limit   int
	window  time.Duration
}

type rateBucket struct {
	count     int
	windowStart time.Time
}

// NewIPRateLimiter creates an IP rate limiter.
func NewIPRateLimiter(limit int, window time.Duration) *IPRateLimiter {
	return &IPRateLimiter{
		counts: make(map[string]*rateBucket),
		limit:  limit,
		window: window,
	}
}

// Allow checks if a connection from the given IP is allowed.
func (r *IPRateLimiter) Allow(ip string) bool {
	r.mu.Lock()
	defer r.mu.Unlock()

	now := time.Now()
	b, ok := r.counts[ip]
	if !ok || now.Sub(b.windowStart) >= r.window {
		r.counts[ip] = &rateBucket{count: 1, windowStart: now}
		return true
	}

	if b.count >= r.limit {
		return false
	}
	b.count++
	return true
}

// SPFResult represents the result of an SPF check.
type SPFResult string

const (
	SPFPass      SPFResult = "pass"
	SPFFail      SPFResult = "fail"
	SPFSoftFail  SPFResult = "softfail"
	SPFNeutral   SPFResult = "neutral"
	SPFNone      SPFResult = "none"
	SPFTempError SPFResult = "temperror"
	SPFPermError SPFResult = "permerror"
)

// SPFChecker performs SPF validation.
type SPFChecker struct{}

// NewSPFChecker creates an SPF checker.
func NewSPFChecker() *SPFChecker { return &SPFChecker{} }

// Check performs an SPF check for the given sender domain and IP.
func (s *SPFChecker) Check(ctx context.Context, senderDomain, ip string) SPFResult {
	// Look up SPF TXT record
	records, err := net.DefaultResolver.LookupTXT(ctx, senderDomain)
	if err != nil {
		return SPFTempError
	}

	for _, r := range records {
		if !strings.HasPrefix(r, "v=spf1") {
			continue
		}
		// Basic SPF parsing: check for ip4/ip6 mechanisms
		if strings.Contains(r, "+all") {
			return SPFPass
		}
		if strings.Contains(r, "-all") {
			if strings.Contains(r, "ip4:"+ip) {
				return SPFPass
			}
			return SPFFail
		}
		if strings.Contains(r, "~all") {
			if strings.Contains(r, "ip4:"+ip) {
				return SPFPass
			}
			return SPFSoftFail
		}
		return SPFNeutral
	}
	return SPFNone
}

// Greylister implements greylisting with a local in-memory store.
type Greylister struct {
	mu      sync.Mutex
	entries map[string]time.Time
	delay   time.Duration
	ttl     time.Duration
}

// NewGreylister creates a greylister with the given delay and entry TTL.
func NewGreylister(delay, ttl time.Duration) *Greylister {
	return &Greylister{
		entries: make(map[string]time.Time),
		delay:   delay,
		ttl:     ttl,
	}
}

// Check checks the greylist triplet (IP, sender, recipient).
// Returns nil if the message should be accepted, error if it should be deferred.
func (g *Greylister) Check(ip, sender, recipient string) error {
	key := fmt.Sprintf("%s|%s|%s", ip, sender, recipient)

	g.mu.Lock()
	defer g.mu.Unlock()

	firstSeen, exists := g.entries[key]
	now := time.Now()

	if !exists {
		g.entries[key] = now
		return fmt.Errorf("451 4.7.1 Greylisting in effect, try again later")
	}

	// Check if enough time has passed
	if now.Sub(firstSeen) < g.delay {
		return fmt.Errorf("451 4.7.1 Greylisting in effect, try again later")
	}

	// Check if entry has expired
	if now.Sub(firstSeen) > g.ttl {
		g.entries[key] = now
		return fmt.Errorf("451 4.7.1 Greylisting in effect, try again later")
	}

	return nil // Accepted
}

// Cleanup removes expired entries.
func (g *Greylister) Cleanup() {
	g.mu.Lock()
	defer g.mu.Unlock()

	now := time.Now()
	for key, firstSeen := range g.entries {
		if now.Sub(firstSeen) > g.ttl {
			delete(g.entries, key)
		}
	}
}
