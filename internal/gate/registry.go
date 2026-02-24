package gate

import (
	"fmt"
	"sync"
)

// Registry holds registered payment adapters and routes to the primary one.
type Registry struct {
	mu       sync.RWMutex
	adapters map[string]PaymentAdapter
	primary  string
}

// NewRegistry creates an empty adapter registry.
func NewRegistry() *Registry {
	return &Registry{
		adapters: make(map[string]PaymentAdapter),
	}
}

// Register adds an adapter. The first registered adapter becomes the primary.
func (r *Registry) Register(adapter PaymentAdapter) {
	r.mu.Lock()
	defer r.mu.Unlock()
	name := adapter.Name()
	r.adapters[name] = adapter
	if r.primary == "" {
		r.primary = name
	}
}

// SetPrimary sets the primary adapter by name. Returns an error if not found.
func (r *Registry) SetPrimary(name string) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	if _, ok := r.adapters[name]; !ok {
		return fmt.Errorf("adapter %q not registered", name)
	}
	r.primary = name
	return nil
}

// Primary returns the primary adapter.
func (r *Registry) Primary() (PaymentAdapter, error) {
	r.mu.RLock()
	defer r.mu.RUnlock()
	if r.primary == "" {
		return nil, fmt.Errorf("no adapters registered")
	}
	return r.adapters[r.primary], nil
}

// Get returns a specific adapter by name.
func (r *Registry) Get(name string) (PaymentAdapter, bool) {
	r.mu.RLock()
	defer r.mu.RUnlock()
	a, ok := r.adapters[name]
	return a, ok
}
