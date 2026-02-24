package config

import (
	"context"
	"fmt"
	"os"
	"strings"
)

// SecretResolver resolves a secret reference to its value.
type SecretResolver interface {
	Resolve(ctx context.Context, key string) (string, error)
}

// CompositeResolver dispatches to the correct resolver based on prefix.
type CompositeResolver struct {
	resolvers map[string]SecretResolver
}

// NewCompositeResolver creates a resolver with env: and file: support.
func NewCompositeResolver() *CompositeResolver {
	return &CompositeResolver{
		resolvers: map[string]SecretResolver{
			"env":  &EnvResolver{},
			"file": &FileResolver{},
		},
	}
}

// RegisterResolver adds a resolver for the given prefix (e.g. "secret" for GCP Secret Manager).
func (cr *CompositeResolver) RegisterResolver(prefix string, r SecretResolver) {
	cr.resolvers[prefix] = r
}

// Resolve parses "prefix:key" and dispatches to the matching resolver.
func (cr *CompositeResolver) Resolve(ctx context.Context, ref string) (string, error) {
	parts := strings.SplitN(ref, ":", 2)
	if len(parts) != 2 {
		return "", fmt.Errorf("config: invalid ref format: %s (expected prefix:key)", ref)
	}

	resolver, ok := cr.resolvers[parts[0]]
	if !ok {
		return "", fmt.Errorf("config: unknown ref type: %s", parts[0])
	}

	return resolver.Resolve(ctx, parts[1])
}

// EnvResolver resolves environment variables.
type EnvResolver struct{}

func (r *EnvResolver) Resolve(_ context.Context, key string) (string, error) {
	val, ok := os.LookupEnv(key)
	if !ok {
		return "", fmt.Errorf("config: env var %s not set", key)
	}
	return val, nil
}

// FileResolver reads secrets from files.
type FileResolver struct{}

func (r *FileResolver) Resolve(_ context.Context, path string) (string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return "", fmt.Errorf("config: read secret file %s: %w", path, err)
	}
	return strings.TrimSpace(string(data)), nil
}
