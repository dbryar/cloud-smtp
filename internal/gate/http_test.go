package gate

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgtype"
	"github.com/dbryar/cloud-smtp/internal/db"
)

func setupHTTPTest(t *testing.T) (*PaymentServer, *mockTokenStore, *MockAdapter) {
	t.Helper()
	store := newMockTokenStore()
	adapter := NewMockAdapter("http://localhost:8080")
	server := NewPaymentServer(store, adapter)
	return server, store, adapter
}

func TestHTTP_HandlePayment_MissingToken(t *testing.T) {
	server, _, _ := setupHTTPTest(t)

	req := httptest.NewRequest(http.MethodGet, "/pay", nil)
	rec := httptest.NewRecorder()
	server.HandlePayment(rec, req)

	if rec.Code != http.StatusBadRequest {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusBadRequest)
	}
}

func TestHTTP_HandlePayment_NotFound(t *testing.T) {
	server, _, _ := setupHTTPTest(t)

	req := httptest.NewRequest(http.MethodGet, "/pay?token=nonexistent", nil)
	rec := httptest.NewRecorder()
	server.HandlePayment(rec, req)

	if rec.Code != http.StatusNotFound {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusNotFound)
	}
}

func TestHTTP_HandlePayment_Pending(t *testing.T) {
	server, store, _ := setupHTTPTest(t)

	// Create a pending token in the store.
	var costNum pgtype.Numeric
	_ = costNum.Scan("1.50")
	store.tokens["abc123"] = db.PaymentGateToken{
		Hash:       "abc123",
		MtaDomain:  "test.com",
		MailFrom:   "user@test.com",
		RcptTo:     "admin@example.com",
		CostUsd:    costNum,
		Status:     "pending",
		WalletAddr: "0xABC",
		ExpiresAt:  pgtype.Timestamptz{Time: time.Now().Add(time.Hour), Valid: true},
	}

	req := httptest.NewRequest(http.MethodGet, "/pay?token=abc123", nil)
	rec := httptest.NewRecorder()
	server.HandlePayment(rec, req)

	if rec.Code != http.StatusPaymentRequired {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusPaymentRequired)
	}

	var resp paymentResponse
	json.NewDecoder(rec.Body).Decode(&resp)
	if resp.Amount != 1.50 {
		t.Errorf("amount = %v, want 1.50", resp.Amount)
	}
	if resp.WalletAddr != "0xABC" {
		t.Errorf("wallet = %q, want %q", resp.WalletAddr, "0xABC")
	}
}

func TestHTTP_HandlePayment_Paid(t *testing.T) {
	server, store, _ := setupHTTPTest(t)

	store.tokens["paid123"] = db.PaymentGateToken{
		Hash:   "paid123",
		Status: "paid",
	}

	req := httptest.NewRequest(http.MethodGet, "/pay?token=paid123", nil)
	rec := httptest.NewRecorder()
	server.HandlePayment(rec, req)

	if rec.Code != http.StatusOK {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusOK)
	}
}

func TestHTTP_HandlePayment_Expired(t *testing.T) {
	server, store, _ := setupHTTPTest(t)

	store.tokens["exp123"] = db.PaymentGateToken{
		Hash:   "exp123",
		Status: "expired",
	}

	req := httptest.NewRequest(http.MethodGet, "/pay?token=exp123", nil)
	rec := httptest.NewRecorder()
	server.HandlePayment(rec, req)

	if rec.Code != http.StatusGone {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusGone)
	}
}

func TestHTTP_HandlePaymentConfirm_Success(t *testing.T) {
	server, store, adapter := setupHTTPTest(t)

	// Create pending token.
	store.tokens["tok1"] = db.PaymentGateToken{
		Hash:   "tok1",
		Status: "pending",
	}

	// Mock adapter must know about this token.
	adapter.mu.Lock()
	adapter.challenges["tok1"] = &Challenge{Token: "tok1"}
	adapter.paid["tok1"] = true
	adapter.mu.Unlock()

	body, _ := json.Marshal(confirmRequest{Token: "tok1", TxHash: "0xdeadbeef"})
	req := httptest.NewRequest(http.MethodPost, "/pay/confirm", bytes.NewReader(body))
	rec := httptest.NewRecorder()
	server.HandlePaymentConfirm(rec, req)

	if rec.Code != http.StatusOK {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusOK)
	}

	// Check token is now paid in store.
	tok, _ := store.GetPaymentToken(context.Background(), "tok1")
	if tok.Status != "paid" {
		t.Errorf("token status = %q, want %q", tok.Status, "paid")
	}
}

func TestHTTP_HandlePaymentConfirm_NotPaid(t *testing.T) {
	server, store, adapter := setupHTTPTest(t)

	store.tokens["tok2"] = db.PaymentGateToken{
		Hash:   "tok2",
		Status: "pending",
	}

	adapter.mu.Lock()
	adapter.challenges["tok2"] = &Challenge{Token: "tok2"}
	adapter.mu.Unlock()

	body, _ := json.Marshal(confirmRequest{Token: "tok2"})
	req := httptest.NewRequest(http.MethodPost, "/pay/confirm", bytes.NewReader(body))
	rec := httptest.NewRecorder()
	server.HandlePaymentConfirm(rec, req)

	if rec.Code != http.StatusPaymentRequired {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusPaymentRequired)
	}
}

func TestHTTP_HandlePaymentConfirm_WrongMethod(t *testing.T) {
	server, _, _ := setupHTTPTest(t)

	req := httptest.NewRequest(http.MethodGet, "/pay/confirm", nil)
	rec := httptest.NewRecorder()
	server.HandlePaymentConfirm(rec, req)

	if rec.Code != http.StatusMethodNotAllowed {
		t.Errorf("status = %d, want %d", rec.Code, http.StatusMethodNotAllowed)
	}
}
