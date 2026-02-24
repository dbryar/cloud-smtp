package smtpd

import (
	"context"
	"encoding/json"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"testing"
	"time"
)

func TestHTTPDeliveryBackendSuccess(t *testing.T) {
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Op   string         `json:"op"`
			Args map[string]any `json:"args"`
		}
		json.NewDecoder(r.Body).Decode(&req)

		if req.Op != "v1:mail.ingest" {
			t.Errorf("op = %q, want v1:mail.ingest", req.Op)
		}

		json.NewEncoder(w).Encode(map[string]any{
			"state": "complete",
			"result": map[string]any{
				"stored": []map[string]any{
					{"recipient": "bob@example.com", "messageId": 12345, "mailboxId": "uuid-1"},
				},
				"count": 1,
			},
		})
	}))
	defer ts.Close()

	backend := NewHTTPDeliveryBackend(ts.URL, "secret", 5*time.Second, 0)

	env := &DeliveryEnvelope{
		EnvelopeFrom: "alice@example.com",
		EnvelopeTo:   []string{"bob@example.com"},
		RemoteAddr:   "192.168.1.1:25",
		RawMessage:   EncodeRawMessage([]byte("test message")),
		TrustScore:   75.0,
		TrustLevel:   "trusted",
		SPFResult:    "pass",
		DKIMResult:   "pass",
		DMARCResult:  "pass",
		ReceivedAt:   time.Now(),
	}

	result, err := backend.Deliver(context.Background(), env)
	if err != nil {
		t.Fatalf("Deliver: %v", err)
	}
	if len(result.Stored) != 1 {
		t.Fatalf("Stored = %d, want 1", len(result.Stored))
	}
	if result.Stored[0].Recipient != "bob@example.com" {
		t.Errorf("Recipient = %q, want bob@example.com", result.Stored[0].Recipient)
	}
}

func TestHTTPDeliveryBackendRetry(t *testing.T) {
	attempts := 0
	ts := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		attempts++
		if attempts < 3 {
			w.WriteHeader(http.StatusInternalServerError)
			json.NewEncoder(w).Encode(map[string]any{
				"state": "error",
				"error": map[string]any{"code": "internal", "message": "server error"},
			})
			return
		}
		json.NewEncoder(w).Encode(map[string]any{
			"state": "complete",
			"result": map[string]any{
				"stored": []map[string]any{{"recipient": "bob@example.com"}},
				"count":  1,
			},
		})
	}))
	defer ts.Close()

	backend := NewHTTPDeliveryBackend(ts.URL, "secret", 5*time.Second, 3)

	env := &DeliveryEnvelope{
		EnvelopeFrom: "alice@example.com",
		EnvelopeTo:   []string{"bob@example.com"},
		RawMessage:   EncodeRawMessage([]byte("test")),
		ReceivedAt:   time.Now(),
	}

	result, err := backend.Deliver(context.Background(), env)
	if err != nil {
		t.Fatalf("Deliver: %v", err)
	}
	if attempts != 3 {
		t.Errorf("attempts = %d, want 3", attempts)
	}
	if len(result.Stored) != 1 {
		t.Errorf("Stored = %d, want 1", len(result.Stored))
	}
}

func TestLogDeliveryBackend(t *testing.T) {
	logger := slog.New(slog.NewJSONHandler(os.Stderr, nil))
	backend := NewLogDeliveryBackend(logger)

	env := &DeliveryEnvelope{
		EnvelopeFrom: "alice@example.com",
		EnvelopeTo:   []string{"bob@example.com", "carol@example.com"},
		TrustScore:   80.0,
		TrustLevel:   "verified",
	}

	result, err := backend.Deliver(context.Background(), env)
	if err != nil {
		t.Fatalf("Deliver: %v", err)
	}
	if len(result.Stored) != 2 {
		t.Errorf("Stored = %d, want 2", len(result.Stored))
	}
}

func TestEncodeRawMessage(t *testing.T) {
	data := []byte("test message content")
	encoded := EncodeRawMessage(data)
	if encoded == "" {
		t.Error("EncodeRawMessage returned empty string")
	}
}
