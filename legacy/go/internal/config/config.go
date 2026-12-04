// Package config provides configuration loading and secret resolution.
package config

import (
	"encoding/json"
	"fmt"
	"os"
)

// GlobalConfig represents the top-level configuration.
type GlobalConfig struct {
	Version  string          `json:"version"`
	Server   ServerConfig    `json:"server"`
	Database DatabaseConfig  `json:"database"`
	Storage  StorageConfig   `json:"storage"`
	Auth     AuthConfig      `json:"auth"`
	Defaults DefaultsConfig  `json:"defaults"`
}

type ServerConfig struct {
	SMTPPorts []int `json:"smtp_ports"`
	APIPort   int   `json:"api_port"`
	IMAPPort  int   `json:"imap_port"`
}

type DatabaseConfig struct {
	Provider           string `json:"provider"`
	ConnectionStringRef string `json:"connection_string_ref"`
}

type StorageConfig struct {
	Adapter        string `json:"adapter"`
	BucketRef      string `json:"bucket_ref"`
	CredentialsRef string `json:"credentials_ref,omitempty"`
}

type AuthConfig struct {
	OryURL        string `json:"ory_url"`
	OryAdminKeyRef string `json:"ory_admin_key_ref,omitempty"`
}

type DefaultsConfig struct {
	Relay             string `json:"relay"`
	TrustThreshold    int    `json:"trust_threshold"`
	MaxMessageSizeMB  int    `json:"max_message_size_mb"`
}

// LoadGlobal reads and parses a global.json configuration file.
func LoadGlobal(path string) (*GlobalConfig, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("config: read %s: %w", path, err)
	}

	var cfg GlobalConfig
	if err := json.Unmarshal(data, &cfg); err != nil {
		return nil, fmt.Errorf("config: parse %s: %w", path, err)
	}

	return &cfg, nil
}
