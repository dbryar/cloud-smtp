package gate

import "testing"

func TestGenerateTokenHash_Deterministic(t *testing.T) {
	h1 := GenerateTokenHash("bigcorp.com", "user@bigcorp.com", "admin@example.com")
	h2 := GenerateTokenHash("bigcorp.com", "user@bigcorp.com", "admin@example.com")
	if h1 != h2 {
		t.Errorf("not deterministic: %q != %q", h1, h2)
	}
	if len(h1) != 64 {
		t.Errorf("expected 64-char hex, got %d chars", len(h1))
	}
}

func TestGenerateTokenHash_DifferentInputs(t *testing.T) {
	h1 := GenerateTokenHash("a.com", "x@a.com", "y@b.com")
	h2 := GenerateTokenHash("c.com", "x@a.com", "y@b.com")
	if h1 == h2 {
		t.Error("different MTA domains should produce different hashes")
	}

	h3 := GenerateTokenHash("a.com", "other@a.com", "y@b.com")
	if h1 == h3 {
		t.Error("different senders should produce different hashes")
	}
}
