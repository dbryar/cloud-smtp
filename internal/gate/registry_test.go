package gate

import (
	"testing"
)

func TestRegistry_RegisterAndPrimary(t *testing.T) {
	r := NewRegistry()
	mock := NewMockAdapter("http://localhost")

	r.Register(mock)

	primary, err := r.Primary()
	if err != nil {
		t.Fatalf("Primary: %v", err)
	}
	if primary.Name() != "mock" {
		t.Errorf("Primary().Name() = %q, want %q", primary.Name(), "mock")
	}
}

func TestRegistry_EmptyPrimary(t *testing.T) {
	r := NewRegistry()

	_, err := r.Primary()
	if err == nil {
		t.Error("expected error for empty registry")
	}
}

func TestRegistry_SetPrimary(t *testing.T) {
	r := NewRegistry()
	mock1 := NewMockAdapter("http://a")
	mock2 := &namedMockAdapter{MockAdapter: NewMockAdapter("http://b"), name: "mock2"}

	r.Register(mock1)
	r.Register(mock2)

	if err := r.SetPrimary("mock2"); err != nil {
		t.Fatalf("SetPrimary: %v", err)
	}

	primary, _ := r.Primary()
	if primary.Name() != "mock2" {
		t.Errorf("Primary().Name() = %q, want %q", primary.Name(), "mock2")
	}
}

func TestRegistry_SetPrimaryNotFound(t *testing.T) {
	r := NewRegistry()
	if err := r.SetPrimary("nonexistent"); err == nil {
		t.Error("expected error for nonexistent adapter")
	}
}

func TestRegistry_Get(t *testing.T) {
	r := NewRegistry()
	mock := NewMockAdapter("http://localhost")
	r.Register(mock)

	got, ok := r.Get("mock")
	if !ok {
		t.Fatal("Get returned false")
	}
	if got.Name() != "mock" {
		t.Errorf("Get().Name() = %q, want %q", got.Name(), "mock")
	}

	_, ok = r.Get("nonexistent")
	if ok {
		t.Error("Get returned true for nonexistent adapter")
	}
}

// namedMockAdapter wraps MockAdapter with a custom name for testing registry.
type namedMockAdapter struct {
	*MockAdapter
	name string
}

func (n *namedMockAdapter) Name() string { return n.name }
