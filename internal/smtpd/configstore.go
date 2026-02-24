package smtpd

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

// ConfigVersion describes a cached config version.
type ConfigVersion struct {
	Number    int
	Path      string
	CreatedAt time.Time
}

// ConfigStore manages versioned SMTP config files and optional API pulls.
type ConfigStore struct {
	cacheDir string
	apiURL   string
	secret   string
	ttl      time.Duration
	client   *http.Client
}

// NewConfigStore creates a config store.
func NewConfigStore(cacheDir, apiURL, secret string, ttl time.Duration) *ConfigStore {
	return &ConfigStore{
		cacheDir: cacheDir,
		apiURL:   apiURL,
		secret:   secret,
		ttl:      ttl,
		client:   &http.Client{Timeout: 10 * time.Second},
	}
}

// Load reads the best available config. If the TTL has expired and an API URL
// is configured, it attempts a pull first. Falls back to the latest cached
// version, then previous versions.
func (cs *ConfigStore) Load(ctx context.Context) (*SMTPConfig, error) {
	// If API mode, attempt pull when TTL expired
	if cs.apiURL != "" && cs.ttlExpired() {
		cfg, err := cs.Pull(ctx)
		if err == nil {
			return cfg, nil
		}
		// Pull failed, fall through to cache
	}

	return cs.loadFromCache()
}

// Pull fetches config from v1:smtp.config, validates, and writes a new version.
// On failure, returns the latest cached version.
func (cs *ConfigStore) Pull(ctx context.Context) (*SMTPConfig, error) {
	data, err := cs.fetchFromAPI(ctx)
	if err != nil {
		// Try cache on API failure
		cached, cacheErr := cs.loadFromCache()
		if cacheErr != nil {
			return nil, fmt.Errorf("pull failed (%w) and no cache available (%w)", err, cacheErr)
		}
		return cached, nil
	}

	// Parse and validate
	cfg, err := ParseConfig(data)
	if err != nil {
		cached, cacheErr := cs.loadFromCache()
		if cacheErr != nil {
			return nil, fmt.Errorf("pulled config invalid (%w) and no cache available (%w)", err, cacheErr)
		}
		return cached, nil
	}

	// Check if different from current
	current, _ := cs.readCurrentVersion()
	if current != nil && bytes.Equal(current, data) {
		cs.touchTTL()
		return cfg, nil
	}

	// Write new version
	if err := cs.writeVersion(data); err != nil {
		return cfg, nil // Config is valid, just failed to cache
	}

	cs.touchTTL()
	return cfg, nil
}

// Versions returns all cached config versions, newest first.
func (cs *ConfigStore) Versions() ([]ConfigVersion, error) {
	entries, err := os.ReadDir(cs.cacheDir)
	if err != nil {
		return nil, err
	}

	var versions []ConfigVersion
	for _, entry := range entries {
		name := entry.Name()
		if !strings.HasPrefix(name, "smtp.v") || !strings.HasSuffix(name, ".json") {
			continue
		}
		numStr := strings.TrimPrefix(name, "smtp.v")
		numStr = strings.TrimSuffix(numStr, ".json")
		num, err := strconv.Atoi(numStr)
		if err != nil {
			continue
		}
		info, _ := entry.Info()
		created := time.Time{}
		if info != nil {
			created = info.ModTime()
		}
		versions = append(versions, ConfigVersion{
			Number:    num,
			Path:      filepath.Join(cs.cacheDir, name),
			CreatedAt: created,
		})
	}

	sort.Slice(versions, func(i, j int) bool {
		return versions[i].Number > versions[j].Number
	})

	return versions, nil
}

func (cs *ConfigStore) fetchFromAPI(ctx context.Context) ([]byte, error) {
	body, err := json.Marshal(map[string]any{
		"op":   "v1:smtp.config",
		"args": map[string]string{"internalSecret": cs.secret},
	})
	if err != nil {
		return nil, err
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, cs.apiURL, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")

	resp, err := cs.client.Do(req)
	if err != nil {
		return nil, fmt.Errorf("api fetch: %w", err)
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("api fetch: status %d", resp.StatusCode)
	}

	var envelope struct {
		State  string          `json:"state"`
		Result json.RawMessage `json:"result"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&envelope); err != nil {
		return nil, fmt.Errorf("api fetch: decode: %w", err)
	}

	if envelope.State != "complete" {
		return nil, fmt.Errorf("api fetch: state=%s", envelope.State)
	}

	return envelope.Result, nil
}

func (cs *ConfigStore) loadFromCache() (*SMTPConfig, error) {
	versions, err := cs.Versions()
	if err != nil || len(versions) == 0 {
		return nil, fmt.Errorf("no cached config versions")
	}

	// Try each version from newest to oldest
	for _, v := range versions {
		data, err := os.ReadFile(v.Path)
		if err != nil {
			continue
		}
		cfg, err := ParseConfig(data)
		if err != nil {
			continue
		}
		return cfg, nil
	}

	return nil, fmt.Errorf("no valid cached config versions")
}

func (cs *ConfigStore) readCurrentVersion() ([]byte, error) {
	currentPath := filepath.Join(cs.cacheDir, "current")
	target, err := os.Readlink(currentPath)
	if err != nil {
		return nil, err
	}
	if !filepath.IsAbs(target) {
		target = filepath.Join(cs.cacheDir, target)
	}
	return os.ReadFile(target)
}

func (cs *ConfigStore) writeVersion(data []byte) error {
	if err := os.MkdirAll(cs.cacheDir, 0755); err != nil {
		return err
	}

	versions, _ := cs.Versions()
	nextNum := 1
	if len(versions) > 0 {
		nextNum = versions[0].Number + 1
	}

	filename := fmt.Sprintf("smtp.v%d.json", nextNum)
	versionPath := filepath.Join(cs.cacheDir, filename)

	if err := os.WriteFile(versionPath, data, 0644); err != nil {
		return err
	}

	// Atomic symlink update
	currentPath := filepath.Join(cs.cacheDir, "current")
	tmpLink := currentPath + ".tmp"
	os.Remove(tmpLink)
	if err := os.Symlink(filename, tmpLink); err != nil {
		return err
	}
	return os.Rename(tmpLink, currentPath)
}

func (cs *ConfigStore) ttlExpired() bool {
	markerPath := filepath.Join(cs.cacheDir, ".last_pull")
	info, err := os.Stat(markerPath)
	if err != nil {
		return true
	}
	return time.Since(info.ModTime()) > cs.ttl
}

func (cs *ConfigStore) touchTTL() {
	markerPath := filepath.Join(cs.cacheDir, ".last_pull")
	_ = os.MkdirAll(cs.cacheDir, 0755)
	_ = os.WriteFile(markerPath, []byte(time.Now().Format(time.RFC3339)), 0644)
}
