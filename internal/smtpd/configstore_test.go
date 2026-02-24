package smtpd

import (
	"context"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestConfigStoreVersions(t *testing.T) {
	dir := t.TempDir()

	// Write two version files
	v1 := `{"version":"1","server":{"domain":"mx1.test.com"},"domains":["test.com"],"delivery":{"url":"http://x"}}`
	v2 := `{"version":"1","server":{"domain":"mx2.test.com"},"domains":["test.com"],"delivery":{"url":"http://x"}}`

	os.WriteFile(filepath.Join(dir, "smtp.v1.json"), []byte(v1), 0644)
	time.Sleep(10 * time.Millisecond)
	os.WriteFile(filepath.Join(dir, "smtp.v2.json"), []byte(v2), 0644)

	cs := NewConfigStore(dir, "", "", 5*time.Minute)

	versions, err := cs.Versions()
	if err != nil {
		t.Fatal(err)
	}
	if len(versions) != 2 {
		t.Fatalf("got %d versions, want 2", len(versions))
	}
	if versions[0].Number != 2 {
		t.Errorf("newest version number = %d, want 2", versions[0].Number)
	}
}

func TestConfigStoreLoadFromCache(t *testing.T) {
	dir := t.TempDir()

	v1 := `{"version":"1","server":{"domain":"mx.test.com"},"domains":["test.com"],"delivery":{"url":"http://x"}}`
	os.WriteFile(filepath.Join(dir, "smtp.v1.json"), []byte(v1), 0644)

	cs := NewConfigStore(dir, "", "", 5*time.Minute)

	cfg, err := cs.Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Server.Domain != "mx.test.com" {
		t.Errorf("Domain = %q, want mx.test.com", cfg.Server.Domain)
	}
}

func TestConfigStoreFallbackOnInvalidVersion(t *testing.T) {
	dir := t.TempDir()

	// v1 is valid, v2 is invalid
	v1 := `{"version":"1","server":{"domain":"mx.test.com"},"domains":["test.com"],"delivery":{"url":"http://x"}}`
	v2 := `{invalid json`

	os.WriteFile(filepath.Join(dir, "smtp.v1.json"), []byte(v1), 0644)
	os.WriteFile(filepath.Join(dir, "smtp.v2.json"), []byte(v2), 0644)

	cs := NewConfigStore(dir, "", "", 5*time.Minute)

	cfg, err := cs.Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	// Should fall back to v1
	if cfg.Server.Domain != "mx.test.com" {
		t.Errorf("Domain = %q, want mx.test.com (fallback to v1)", cfg.Server.Domain)
	}
}

func TestConfigStoreWriteVersion(t *testing.T) {
	dir := t.TempDir()

	cs := NewConfigStore(dir, "", "", 5*time.Minute)

	data := `{"version":"1","server":{"domain":"new.test.com"},"domains":["test.com"],"delivery":{"url":"http://x"}}`
	if err := cs.writeVersion([]byte(data)); err != nil {
		t.Fatal(err)
	}

	versions, err := cs.Versions()
	if err != nil {
		t.Fatal(err)
	}
	if len(versions) != 1 {
		t.Fatalf("got %d versions, want 1", len(versions))
	}
	if versions[0].Number != 1 {
		t.Errorf("version number = %d, want 1", versions[0].Number)
	}

	// Check symlink
	target, err := os.Readlink(filepath.Join(dir, "current"))
	if err != nil {
		t.Fatal(err)
	}
	if target != "smtp.v1.json" {
		t.Errorf("current symlink = %q, want smtp.v1.json", target)
	}
}
