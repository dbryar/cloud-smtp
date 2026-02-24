package config

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

func TestLoadGlobalConfig(t *testing.T) {
	dir := t.TempDir()
	globalJSON := `{
		"version": "1.0",
		"server": {"smtp_ports": [25, 465], "api_port": 443, "imap_port": 993},
		"database": {"provider": "cloudsql", "connection_string_ref": "env:DATABASE_URL"},
		"storage": {"adapter": "local", "bucket_ref": "env:STORAGE_BUCKET"},
		"auth": {"ory_url": "https://auth.example.com"},
		"defaults": {"relay": "mailgun", "trust_threshold": 40, "max_message_size_mb": 25}
	}`
	if err := os.WriteFile(filepath.Join(dir, "global.json"), []byte(globalJSON), 0o644); err != nil {
		t.Fatal(err)
	}

	cfg, err := LoadGlobal(filepath.Join(dir, "global.json"))
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Version != "1.0" {
		t.Fatalf("Version = %s", cfg.Version)
	}
	if cfg.Server.APIPort != 443 {
		t.Fatalf("APIPort = %d", cfg.Server.APIPort)
	}
	if cfg.Defaults.Relay != "mailgun" {
		t.Fatalf("Relay = %s", cfg.Defaults.Relay)
	}
}

func TestLoadGlobalConfig_InvalidJSON(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "global.json"), []byte("{bad json"), 0o644); err != nil {
		t.Fatal(err)
	}
	_, err := LoadGlobal(filepath.Join(dir, "global.json"))
	if err == nil {
		t.Fatal("expected error for invalid JSON")
	}
}

func TestLoadGlobalConfig_MissingFile(t *testing.T) {
	_, err := LoadGlobal("/nonexistent/global.json")
	if err == nil {
		t.Fatal("expected error for missing file")
	}
}

func TestEnvResolver(t *testing.T) {
	t.Setenv("TEST_SECRET_VAR", "secret-value")
	r := &EnvResolver{}
	val, err := r.Resolve(context.Background(), "TEST_SECRET_VAR")
	if err != nil {
		t.Fatal(err)
	}
	if val != "secret-value" {
		t.Fatalf("got %q", val)
	}
}

func TestEnvResolver_Missing(t *testing.T) {
	r := &EnvResolver{}
	_, err := r.Resolve(context.Background(), "DEFINITELY_NOT_SET_XYZ")
	if err == nil {
		t.Fatal("expected error for missing env var")
	}
}

func TestFileResolver(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "secret.txt")
	if err := os.WriteFile(path, []byte("file-secret"), 0o644); err != nil {
		t.Fatal(err)
	}

	r := &FileResolver{}
	val, err := r.Resolve(context.Background(), path)
	if err != nil {
		t.Fatal(err)
	}
	if val != "file-secret" {
		t.Fatalf("got %q", val)
	}
}

func TestCompositeResolver(t *testing.T) {
	t.Setenv("TEST_COMP_VAR", "from-env")
	cr := NewCompositeResolver()

	val, err := cr.Resolve(context.Background(), "env:TEST_COMP_VAR")
	if err != nil {
		t.Fatal(err)
	}
	if val != "from-env" {
		t.Fatalf("got %q", val)
	}
}

func TestCompositeResolver_InvalidFormat(t *testing.T) {
	cr := NewCompositeResolver()
	_, err := cr.Resolve(context.Background(), "nocolon")
	if err == nil {
		t.Fatal("expected error for invalid ref format")
	}
}

func TestCompositeResolver_UnknownPrefix(t *testing.T) {
	cr := NewCompositeResolver()
	_, err := cr.Resolve(context.Background(), "unknown:key")
	if err == nil {
		t.Fatal("expected error for unknown prefix")
	}
}
