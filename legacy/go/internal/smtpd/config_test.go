package smtpd

import (
	"context"
	"os"
	"path/filepath"
	"testing"

	"github.com/dbryar/cloud-smtp/internal/config"
)

func TestLoadConfig(t *testing.T) {
	data := `{
		"version": "1",
		"server": {"listen_addr": ":2525", "domain": "mx.test.com"},
		"domains": ["test.com"],
		"delivery": {"url": "http://localhost:8080/call"},
		"database": {"connection_string_ref": "env:DB_URL"}
	}`

	dir := t.TempDir()
	path := filepath.Join(dir, "smtp.json")
	if err := os.WriteFile(path, []byte(data), 0644); err != nil {
		t.Fatal(err)
	}

	cfg, err := LoadConfig(path)
	if err != nil {
		t.Fatalf("LoadConfig: %v", err)
	}

	if cfg.Server.ListenAddr != ":2525" {
		t.Errorf("ListenAddr = %q, want :2525", cfg.Server.ListenAddr)
	}
	if cfg.Server.Domain != "mx.test.com" {
		t.Errorf("Domain = %q, want mx.test.com", cfg.Server.Domain)
	}
	if len(cfg.Domains) != 1 || cfg.Domains[0] != "test.com" {
		t.Errorf("Domains = %v, want [test.com]", cfg.Domains)
	}
}

func TestConfigDefaults(t *testing.T) {
	data := `{
		"server": {"domain": "mx.test.com"},
		"domains": ["test.com"],
		"delivery": {"url": "http://localhost/call"}
	}`

	cfg, err := ParseConfig([]byte(data))
	if err != nil {
		t.Fatalf("ParseConfig: %v", err)
	}

	if cfg.Version != "1" {
		t.Errorf("Version = %q, want 1", cfg.Version)
	}
	if cfg.Server.ListenAddr != ":25" {
		t.Errorf("ListenAddr = %q, want :25", cfg.Server.ListenAddr)
	}
	if cfg.Server.MaxRecipients != 100 {
		t.Errorf("MaxRecipients = %d, want 100", cfg.Server.MaxRecipients)
	}
	if cfg.Delivery.TimeoutSecs != 30 {
		t.Errorf("Delivery.TimeoutSecs = %d, want 30", cfg.Delivery.TimeoutSecs)
	}
	if cfg.Delivery.RetryCount != 3 {
		t.Errorf("Delivery.RetryCount = %d, want 3", cfg.Delivery.RetryCount)
	}
	if cfg.Trust.Weights.IPReputation != 0.20 {
		t.Errorf("Trust.Weights.IPReputation = %f, want 0.20", cfg.Trust.Weights.IPReputation)
	}
	if cfg.Health.ListenAddr != ":8025" {
		t.Errorf("Health.ListenAddr = %q, want :8025", cfg.Health.ListenAddr)
	}
}

func TestConfigValidate(t *testing.T) {
	tests := []struct {
		name    string
		cfg     SMTPConfig
		wantErr bool
	}{
		{
			name:    "empty domain",
			cfg:     SMTPConfig{Domains: []string{"test.com"}, Delivery: DeliveryCfg{URL: "http://x"}},
			wantErr: true,
		},
		{
			name:    "empty domains list",
			cfg:     SMTPConfig{Server: ServerCfg{Domain: "mx"}, Delivery: DeliveryCfg{URL: "http://x"}},
			wantErr: true,
		},
		{
			name:    "empty delivery URL",
			cfg:     SMTPConfig{Server: ServerCfg{Domain: "mx"}, Domains: []string{"x.com"}},
			wantErr: true,
		},
		{
			name: "valid",
			cfg: SMTPConfig{
				Server:   ServerCfg{Domain: "mx.test.com"},
				Domains:  []string{"test.com"},
				Delivery: DeliveryCfg{URL: "http://localhost/call"},
			},
			wantErr: false,
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			err := tt.cfg.Validate()
			if (err != nil) != tt.wantErr {
				t.Errorf("Validate() error = %v, wantErr %v", err, tt.wantErr)
			}
		})
	}
}

func TestConfigResolveSecrets(t *testing.T) {
	t.Setenv("TEST_SMTP_SECRET", "my-secret")

	data := `{
		"server": {"domain": "mx.test.com"},
		"domains": ["test.com"],
		"delivery": {"url": "http://localhost/call", "secret_ref": "env:TEST_SMTP_SECRET"},
		"database": {"connection_string_ref": "env:TEST_SMTP_SECRET"}
	}`

	cfg, err := ParseConfig([]byte(data))
	if err != nil {
		t.Fatal(err)
	}

	resolver := config.NewCompositeResolver()
	if err := cfg.ResolveSecrets(context.Background(), resolver); err != nil {
		t.Fatalf("ResolveSecrets: %v", err)
	}

	if cfg.Delivery.SecretRef != "my-secret" {
		t.Errorf("Delivery.SecretRef = %q, want my-secret", cfg.Delivery.SecretRef)
	}
	if cfg.Database.ConnectionStringRef != "my-secret" {
		t.Errorf("Database.ConnectionStringRef = %q, want my-secret", cfg.Database.ConnectionStringRef)
	}
}
