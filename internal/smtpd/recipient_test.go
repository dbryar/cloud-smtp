package smtpd

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
)

func TestStaticBackendExactMatch(t *testing.T) {
	dir := t.TempDir()
	mapFile := filepath.Join(dir, "recipients.map")
	os.WriteFile(mapFile, []byte("alice@example.com OK\nbob@example.com OK\n"), 0644)

	sb, err := newStaticBackend(mapFile)
	if err != nil {
		t.Fatal(err)
	}

	exists, err := sb.Validate(context.Background(), "alice@example.com")
	if err != nil || !exists {
		t.Errorf("alice should exist, got exists=%v err=%v", exists, err)
	}

	exists, _ = sb.Validate(context.Background(), "unknown@example.com")
	if exists {
		t.Error("unknown should not exist")
	}
}

func TestStaticBackendCatchAll(t *testing.T) {
	dir := t.TempDir()
	mapFile := filepath.Join(dir, "recipients.map")
	os.WriteFile(mapFile, []byte("@catchall.com OK\n"), 0644)

	sb, err := newStaticBackend(mapFile)
	if err != nil {
		t.Fatal(err)
	}

	exists, _ := sb.Validate(context.Background(), "anyone@catchall.com")
	if !exists {
		t.Error("catch-all should match anyone@catchall.com")
	}

	exists, _ = sb.Validate(context.Background(), "anyone@other.com")
	if exists {
		t.Error("catch-all should not match anyone@other.com")
	}
}

func TestStaticBackendComments(t *testing.T) {
	dir := t.TempDir()
	mapFile := filepath.Join(dir, "recipients.map")
	os.WriteFile(mapFile, []byte("# comment\nalice@example.com OK\n\n# another comment\n"), 0644)

	sb, err := newStaticBackend(mapFile)
	if err != nil {
		t.Fatal(err)
	}

	exists, _ := sb.Validate(context.Background(), "alice@example.com")
	if !exists {
		t.Error("alice should exist after parsing with comments")
	}
}

func TestAPIBackend(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Op   string `json:"op"`
			Args struct {
				Address string `json:"address"`
			} `json:"args"`
		}
		json.NewDecoder(r.Body).Decode(&req)

		exists := req.Args.Address == "alice@example.com"
		json.NewEncoder(w).Encode(map[string]any{
			"state": "complete",
			"result": map[string]bool{
				"exists": exists,
			},
		})
	}))
	defer ts.Close()

	ab := &apiBackend{
		url:    ts.URL,
		secret: "test",
		client: ts.Client(),
	}

	exists, err := ab.Validate(context.Background(), "alice@example.com")
	if err != nil || !exists {
		t.Errorf("alice should exist via API, got exists=%v err=%v", exists, err)
	}

	exists, err = ab.Validate(context.Background(), "unknown@example.com")
	if err != nil {
		t.Fatalf("unexpected error: %v", err)
	}
	if exists {
		t.Error("unknown should not exist via API")
	}
}

func TestRecipientValidatorDomainCheck(t *testing.T) {
	dir := t.TempDir()
	mapFile := filepath.Join(dir, "recipients.map")
	os.WriteFile(mapFile, []byte("alice@example.com OK\n"), 0644)

	v, err := NewRecipientValidator(
		RecipientsCfg{
			Backends: []string{"static"},
			Static:   StaticRecipientCfg{MapFile: mapFile},
		},
		[]string{"example.com"},
	)
	if err != nil {
		t.Fatal(err)
	}

	// Valid domain + valid address
	if err := v.ValidateRecipient(context.Background(), "alice@example.com"); err != nil {
		t.Errorf("alice@example.com should be valid: %v", err)
	}

	// Invalid domain
	if err := v.ValidateRecipient(context.Background(), "alice@other.com"); err == nil {
		t.Error("alice@other.com should fail domain check")
	}

	// Valid domain, unknown address
	if err := v.ValidateRecipient(context.Background(), "unknown@example.com"); err == nil {
		t.Error("unknown@example.com should fail recipient check")
	}
}
