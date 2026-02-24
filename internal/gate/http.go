package gate

import (
	"encoding/json"
	"net/http"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgtype"
	"github.com/dbryar/cloud-smtp/internal/db"
)

// PaymentServer serves the HTTP payment page for the payment gate.
type PaymentServer struct {
	store   TokenStore
	adapter PaymentAdapter
}

// NewPaymentServer creates a PaymentServer.
func NewPaymentServer(store TokenStore, adapter PaymentAdapter) *PaymentServer {
	return &PaymentServer{store: store, adapter: adapter}
}

// paymentResponse is the JSON response for the payment page.
type paymentResponse struct {
	Token      string  `json:"token"`
	Status     string  `json:"status"`
	Amount     float64 `json:"amount,omitempty"`
	Currency   string  `json:"currency,omitempty"`
	WalletAddr string  `json:"wallet_addr,omitempty"`
	ExpiresAt  string  `json:"expires_at,omitempty"`
	Message    string  `json:"message,omitempty"`
}

// confirmRequest is the JSON body for payment confirmation.
type confirmRequest struct {
	Token  string `json:"token"`
	TxHash string `json:"tx_hash"`
}

// HandlePayment serves GET /pay?token=xxx.
// Returns 402 Payment Required for pending tokens, 200 for paid tokens.
func (s *PaymentServer) HandlePayment(w http.ResponseWriter, r *http.Request) {
	tokenHash := r.URL.Query().Get("token")
	if tokenHash == "" {
		writeJSON(w, http.StatusBadRequest, paymentResponse{Message: "missing token parameter"})
		return
	}

	token, err := s.store.GetPaymentToken(r.Context(), tokenHash)
	if err != nil {
		if err == pgx.ErrNoRows {
			writeJSON(w, http.StatusNotFound, paymentResponse{
				Token:   tokenHash,
				Message: "token not found",
			})
			return
		}
		writeJSON(w, http.StatusInternalServerError, paymentResponse{Message: "internal error"})
		return
	}

	switch token.Status {
	case "pending":
		cost := numericToFloat(token.CostUsd)
		writeJSON(w, http.StatusPaymentRequired, paymentResponse{
			Token:      token.Hash,
			Status:     "pending",
			Amount:     cost,
			Currency:   "USD",
			WalletAddr: token.WalletAddr,
			ExpiresAt:  token.ExpiresAt.Time.Format(time.RFC3339),
		})

	case "paid":
		writeJSON(w, http.StatusOK, paymentResponse{
			Token:   token.Hash,
			Status:  "paid",
			Message: "Payment confirmed. Retry your SMTP delivery.",
		})

	case "consumed":
		writeJSON(w, http.StatusGone, paymentResponse{
			Token:   token.Hash,
			Status:  "consumed",
			Message: "Token already used.",
		})

	case "expired":
		writeJSON(w, http.StatusGone, paymentResponse{
			Token:   token.Hash,
			Status:  "expired",
			Message: "Token has expired. Retry RCPT TO for a new challenge.",
		})

	default:
		writeJSON(w, http.StatusInternalServerError, paymentResponse{Message: "unknown token status"})
	}
}

// HandlePaymentConfirm handles POST /pay/confirm.
// Verifies payment via the adapter and marks the token as paid.
func (s *PaymentServer) HandlePaymentConfirm(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, paymentResponse{Message: "POST required"})
		return
	}

	var req confirmRequest
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, paymentResponse{Message: "invalid JSON body"})
		return
	}

	if req.Token == "" {
		writeJSON(w, http.StatusBadRequest, paymentResponse{Message: "missing token"})
		return
	}

	// Check the token exists and is pending.
	token, err := s.store.GetPaymentToken(r.Context(), req.Token)
	if err != nil {
		if err == pgx.ErrNoRows {
			writeJSON(w, http.StatusNotFound, paymentResponse{Token: req.Token, Message: "token not found"})
			return
		}
		writeJSON(w, http.StatusInternalServerError, paymentResponse{Message: "internal error"})
		return
	}

	if token.Status != "pending" {
		writeJSON(w, http.StatusConflict, paymentResponse{
			Token:   req.Token,
			Status:  token.Status,
			Message: "token is not in pending state",
		})
		return
	}

	// Verify with the adapter (mock adapter just checks MarkPaid was called).
	if err := s.adapter.VerifyPayment(r.Context(), req.Token); err != nil {
		if err == ErrNotPaid {
			writeJSON(w, http.StatusPaymentRequired, paymentResponse{
				Token:   req.Token,
				Status:  "pending",
				Message: "payment not yet received",
			})
			return
		}
		writeJSON(w, http.StatusInternalServerError, paymentResponse{Message: "verification failed"})
		return
	}

	// Mark as paid in DB.
	now := pgtype.Timestamptz{Time: time.Now(), Valid: true}
	if err := s.store.UpdatePaymentTokenStatus(r.Context(), db.UpdatePaymentTokenStatusParams{
		Hash:   req.Token,
		Status: "paid",
		PaidAt: now,
		TxHash: pgtype.Text{String: req.TxHash, Valid: req.TxHash != ""},
	}); err != nil {
		writeJSON(w, http.StatusInternalServerError, paymentResponse{Message: "failed to update token"})
		return
	}

	writeJSON(w, http.StatusOK, paymentResponse{
		Token:   req.Token,
		Status:  "paid",
		Message: "Payment confirmed. Retry your SMTP delivery.",
	})
}

// RegisterRoutes adds the payment gate HTTP routes to the given mux.
func (s *PaymentServer) RegisterRoutes(mux *http.ServeMux) {
	mux.HandleFunc("/pay", s.HandlePayment)
	mux.HandleFunc("/pay/confirm", s.HandlePaymentConfirm)
}

func writeJSON(w http.ResponseWriter, code int, v interface{}) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(code)
	json.NewEncoder(w).Encode(v)
}
