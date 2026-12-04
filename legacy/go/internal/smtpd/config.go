// Package smtpd implements the standalone SMTP service logic.
// It owns inbound SMTP reception, recipient validation, trust scoring,
// and delivery to a mail store backend via HTTP.
package smtpd

import (
	"context"
	"encoding/json"
	"fmt"
	"os"

	"github.com/dbryar/cloud-smtp/internal/config"
)

// SMTPConfig is the top-level configuration for the SMTP service.
type SMTPConfig struct {
	Version      string           `json:"version"`
	ConfigSource ConfigSourceCfg  `json:"config_source"`
	Server       ServerCfg        `json:"server"`
	Domains      []string         `json:"domains"`
	Recipients   RecipientsCfg    `json:"recipients"`
	Delivery     DeliveryCfg      `json:"delivery"`
	Database     DatabaseCfg      `json:"database"`
	Filters      FiltersCfg       `json:"filters"`
	Trust        TrustCfg         `json:"trust"`
	Gate         GateCfg          `json:"gate"`
	Health       HealthCfg        `json:"health"`
}

// ConfigSourceCfg controls how config is loaded.
type ConfigSourceCfg struct {
	Mode       string `json:"mode"`            // "file" or "api"
	APIURL     string `json:"api_url"`         // URL for v1:smtp.config
	APISecretRef string `json:"api_secret_ref"` // secret ref for auth
	PullTTLSecs int   `json:"pull_ttl_secs"`
	CacheDir   string `json:"cache_dir"`
}

// ServerCfg holds SMTP listener configuration.
type ServerCfg struct {
	ListenAddr    string `json:"listen_addr"`
	Domain        string `json:"domain"`
	MaxRecipients int    `json:"max_recipients"`
	TLSCertRef    string `json:"tls_cert_ref"`
	TLSKeyRef     string `json:"tls_key_ref"`
}

// RecipientsCfg configures recipient validation backends.
type RecipientsCfg struct {
	Backends []string          `json:"backends"` // ordered: "static", "db", "api"
	Static   StaticRecipientCfg `json:"static"`
	DB       DBRecipientCfg     `json:"db"`
	API      APIRecipientCfg    `json:"api"`
}

// StaticRecipientCfg for the static map backend.
type StaticRecipientCfg struct {
	MapFile string `json:"map_file"`
}

// DBRecipientCfg for the database query backend.
type DBRecipientCfg struct {
	ConnectionStringRef string `json:"connection_string_ref"`
	Query               string `json:"query"`
}

// APIRecipientCfg for the API callback backend.
type APIRecipientCfg struct {
	URL        string `json:"url"`
	SecretRef  string `json:"secret_ref"`
	TimeoutSecs int   `json:"timeout_secs"`
}

// DeliveryCfg configures delivery to the mail store.
type DeliveryCfg struct {
	URL        string `json:"url"`
	SecretRef  string `json:"secret_ref"`
	TimeoutSecs int   `json:"timeout_secs"`
	RetryCount int    `json:"retry_count"`
}

// DatabaseCfg configures the SMTP service's own database (reputation/trust).
type DatabaseCfg struct {
	ConnectionStringRef string `json:"connection_string_ref"`
	MaxConns            int    `json:"max_conns"`
}

// FiltersCfg configures SMTP filters.
type FiltersCfg struct {
	RateLimit   RateLimitCfg   `json:"rate_limit"`
	DNSBLZones  []string       `json:"dnsbl_zones"`
	Greylisting GreylistingCfg `json:"greylisting"`
}

// RateLimitCfg configures IP rate limiting.
type RateLimitCfg struct {
	MaxPerIP int `json:"max_per_ip"`
	WindowMs int `json:"window_ms"`
}

// GreylistingCfg configures greylisting.
type GreylistingCfg struct {
	Enabled  bool `json:"enabled"`
	DelaySec int  `json:"delay_sec"`
	TTLSec   int  `json:"ttl_sec"`
}

// TrustCfg configures trust scoring weights.
type TrustCfg struct {
	Weights TrustWeights `json:"weights"`
}

// TrustWeights defines relative weights for trust signals.
type TrustWeights struct {
	IPReputation     float64 `json:"ip_reputation"`
	DomainReputation float64 `json:"domain_reputation"`
	Authentication   float64 `json:"authentication"`
	SenderHistory    float64 `json:"sender_history"`
	UserOverride     float64 `json:"user_override"`
}

// GateCfg configures the reputation gate.
type GateCfg struct {
	Enabled        bool    `json:"enabled"`
	Threshold      float64 `json:"threshold"`
	RejectFloor    float64 `json:"reject_floor"`
	PaymentListen  string  `json:"payment_listen"`
	PaymentBaseURL string  `json:"payment_base_url"`
	WalletAddr     string  `json:"wallet_addr"`
}

// HealthCfg configures the health check endpoint.
type HealthCfg struct {
	ListenAddr string `json:"listen_addr"`
}

// LoadConfig reads and parses an SMTP config JSON file.
func LoadConfig(path string) (*SMTPConfig, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("smtpd config: read %s: %w", path, err)
	}
	return ParseConfig(data)
}

// ParseConfig parses SMTP config from JSON bytes.
func ParseConfig(data []byte) (*SMTPConfig, error) {
	var cfg SMTPConfig
	if err := json.Unmarshal(data, &cfg); err != nil {
		return nil, fmt.Errorf("smtpd config: parse: %w", err)
	}
	if err := cfg.setDefaults(); err != nil {
		return nil, err
	}
	return &cfg, nil
}

// setDefaults applies default values to unset fields.
func (c *SMTPConfig) setDefaults() error {
	if c.Version == "" {
		c.Version = "1"
	}
	if c.Server.ListenAddr == "" {
		c.Server.ListenAddr = ":25"
	}
	if c.Server.MaxRecipients == 0 {
		c.Server.MaxRecipients = 100
	}
	if c.ConfigSource.PullTTLSecs == 0 {
		c.ConfigSource.PullTTLSecs = 300
	}
	if c.Delivery.TimeoutSecs == 0 {
		c.Delivery.TimeoutSecs = 30
	}
	if c.Delivery.RetryCount == 0 {
		c.Delivery.RetryCount = 3
	}
	if c.Database.MaxConns == 0 {
		c.Database.MaxConns = 10
	}
	if c.Filters.RateLimit.MaxPerIP == 0 {
		c.Filters.RateLimit.MaxPerIP = 100
	}
	if c.Filters.RateLimit.WindowMs == 0 {
		c.Filters.RateLimit.WindowMs = 60000
	}
	if c.Gate.Threshold == 0 {
		c.Gate.Threshold = 50.0
	}
	if c.Gate.RejectFloor == 0 {
		c.Gate.RejectFloor = 5.0
	}
	if c.Health.ListenAddr == "" {
		c.Health.ListenAddr = ":8025"
	}
	// Trust weight defaults
	w := &c.Trust.Weights
	if w.IPReputation == 0 && w.DomainReputation == 0 && w.Authentication == 0 &&
		w.SenderHistory == 0 && w.UserOverride == 0 {
		w.IPReputation = 0.20
		w.DomainReputation = 0.25
		w.Authentication = 0.25
		w.SenderHistory = 0.20
		w.UserOverride = 0.10
	}
	return nil
}

// SetDefaultsPublic is the exported version of setDefaults.
func (c *SMTPConfig) SetDefaultsPublic() {
	c.setDefaults()
}

// Validate checks that the config is usable.
func (c *SMTPConfig) Validate() error {
	if c.Server.Domain == "" {
		return fmt.Errorf("smtpd config: server.domain is required")
	}
	if len(c.Domains) == 0 {
		return fmt.Errorf("smtpd config: at least one domain required")
	}
	if c.Delivery.URL == "" {
		return fmt.Errorf("smtpd config: delivery.url is required")
	}
	return nil
}

// ResolveSecrets resolves all secret refs in the config using the given resolver.
func (c *SMTPConfig) ResolveSecrets(ctx context.Context, resolver *config.CompositeResolver) error {
	resolve := func(ref string) (string, error) {
		if ref == "" {
			return "", nil
		}
		return resolver.Resolve(ctx, ref)
	}

	var err error

	if c.ConfigSource.APISecretRef != "" {
		c.ConfigSource.APISecretRef, err = resolve(c.ConfigSource.APISecretRef)
		if err != nil {
			return fmt.Errorf("resolve config_source.api_secret_ref: %w", err)
		}
	}

	if c.Server.TLSCertRef != "" {
		c.Server.TLSCertRef, err = resolve(c.Server.TLSCertRef)
		if err != nil {
			return fmt.Errorf("resolve server.tls_cert_ref: %w", err)
		}
	}

	if c.Server.TLSKeyRef != "" {
		c.Server.TLSKeyRef, err = resolve(c.Server.TLSKeyRef)
		if err != nil {
			return fmt.Errorf("resolve server.tls_key_ref: %w", err)
		}
	}

	if c.Recipients.DB.ConnectionStringRef != "" {
		c.Recipients.DB.ConnectionStringRef, err = resolve(c.Recipients.DB.ConnectionStringRef)
		if err != nil {
			return fmt.Errorf("resolve recipients.db.connection_string_ref: %w", err)
		}
	}

	if c.Recipients.API.SecretRef != "" {
		c.Recipients.API.SecretRef, err = resolve(c.Recipients.API.SecretRef)
		if err != nil {
			return fmt.Errorf("resolve recipients.api.secret_ref: %w", err)
		}
	}

	if c.Delivery.SecretRef != "" {
		c.Delivery.SecretRef, err = resolve(c.Delivery.SecretRef)
		if err != nil {
			return fmt.Errorf("resolve delivery.secret_ref: %w", err)
		}
	}

	if c.Database.ConnectionStringRef != "" {
		c.Database.ConnectionStringRef, err = resolve(c.Database.ConnectionStringRef)
		if err != nil {
			return fmt.Errorf("resolve database.connection_string_ref: %w", err)
		}
	}

	return nil
}
