package smtpd

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"log/slog"
	"net/http"
	"time"
)

// DeliveryEnvelope is what the SMTP service hands off to the mail store.
// Contains raw message + SMTP envelope + trust metadata.
// Does NOT contain mailboxID, threadID, or parentMessageID.
type DeliveryEnvelope struct {
	EnvelopeFrom    string   `json:"envelopeFrom"`
	EnvelopeTo      []string `json:"envelopeTo"`
	RemoteAddr      string   `json:"remoteAddr"`
	RawMessage      string   `json:"rawMessage"`      // Base64-encoded RFC 5322
	TrustScore      float64  `json:"trustScore"`
	TrustLevel      string   `json:"trustLevel"`       // verified/trusted/neutral/suspicious/blocked
	SPFResult       string   `json:"spfResult"`
	DKIMResult      string   `json:"dkimResult"`
	DMARCResult     string   `json:"dmarcResult"`
	ReputationScore float64  `json:"reputationScore"`
	ReceivedAt      time.Time `json:"receivedAt"`
}

// StoredRecipient represents a successfully delivered recipient.
type StoredRecipient struct {
	Recipient string `json:"recipient"`
	MessageID int64  `json:"messageId"`
	MailboxID string `json:"mailboxId"`
}

// FailedRecipient represents a recipient that failed delivery.
type FailedRecipient struct {
	Recipient string `json:"recipient"`
	Error     string `json:"error"`
}

// DeliveryResult is the response from the mail store.
type DeliveryResult struct {
	Stored []StoredRecipient `json:"stored"`
	Failed []FailedRecipient `json:"failed"`
}

// DeliveryBackend delivers messages to a mail store.
type DeliveryBackend interface {
	Deliver(ctx context.Context, env *DeliveryEnvelope) (*DeliveryResult, error)
	Ping(ctx context.Context) error
}

// --- HTTP delivery backend ---

// HTTPDeliveryBackend posts messages to the mail store via v1:mail.ingest.
type HTTPDeliveryBackend struct {
	url        string
	secret     string
	timeout    time.Duration
	retryCount int
	client     *http.Client
}

// NewHTTPDeliveryBackend creates an HTTP delivery backend.
func NewHTTPDeliveryBackend(url, secret string, timeout time.Duration, retryCount int) *HTTPDeliveryBackend {
	return &HTTPDeliveryBackend{
		url:        url,
		secret:     secret,
		timeout:    timeout,
		retryCount: retryCount,
		client:     &http.Client{Timeout: timeout},
	}
}

// Deliver posts the envelope to v1:mail.ingest on the mail store.
func (h *HTTPDeliveryBackend) Deliver(ctx context.Context, env *DeliveryEnvelope) (*DeliveryResult, error) {
	args := map[string]any{
		"rawMessage":     env.RawMessage,
		"envelopeFrom":  env.EnvelopeFrom,
		"envelopeTo":    env.EnvelopeTo,
		"internalSecret": h.secret,
		"remoteAddr":    env.RemoteAddr,
		"trustScore":    env.TrustScore,
		"trustLevel":    env.TrustLevel,
		"spfResult":     env.SPFResult,
		"dkimResult":    env.DKIMResult,
		"dmarcResult":   env.DMARCResult,
	}

	body, err := json.Marshal(map[string]any{
		"op":   "v1:mail.ingest",
		"args": args,
	})
	if err != nil {
		return nil, fmt.Errorf("marshal delivery: %w", err)
	}

	var lastErr error
	for attempt := 0; attempt <= h.retryCount; attempt++ {
		if attempt > 0 {
			// Exponential backoff: 1s, 2s, 4s
			time.Sleep(time.Duration(1<<uint(attempt-1)) * time.Second)
		}

		result, err := h.doPost(ctx, body)
		if err == nil {
			return result, nil
		}
		lastErr = err
	}

	return nil, fmt.Errorf("delivery failed after %d attempts: %w", h.retryCount+1, lastErr)
}

func (h *HTTPDeliveryBackend) doPost(ctx context.Context, body []byte) (*DeliveryResult, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, h.url, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")

	resp, err := h.client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()

	var envelope struct {
		State  string `json:"state"`
		Result struct {
			Stored []StoredRecipient `json:"stored"`
			Count  int               `json:"count"`
		} `json:"result"`
		Error *struct {
			Code    string `json:"code"`
			Message string `json:"message"`
		} `json:"error"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&envelope); err != nil {
		return nil, fmt.Errorf("decode response: %w", err)
	}

	if envelope.State == "error" {
		msg := "unknown error"
		if envelope.Error != nil {
			msg = envelope.Error.Message
		}
		return nil, fmt.Errorf("mail store error: %s", msg)
	}

	return &DeliveryResult{
		Stored: envelope.Result.Stored,
	}, nil
}

// Ping checks connectivity to the mail store.
func (h *HTTPDeliveryBackend) Ping(ctx context.Context) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, h.url+"/../healthz", nil)
	if err != nil {
		return err
	}
	resp, err := h.client.Do(req)
	if err != nil {
		return err
	}
	resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("health check: status %d", resp.StatusCode)
	}
	return nil
}

// --- Log delivery backend (development mode) ---

// LogDeliveryBackend logs deliveries without actually sending them.
type LogDeliveryBackend struct {
	logger *slog.Logger
}

// NewLogDeliveryBackend creates a logging-only delivery backend.
func NewLogDeliveryBackend(logger *slog.Logger) *LogDeliveryBackend {
	return &LogDeliveryBackend{logger: logger}
}

// Deliver logs the envelope details.
func (l *LogDeliveryBackend) Deliver(_ context.Context, env *DeliveryEnvelope) (*DeliveryResult, error) {
	l.logger.Info("delivery (log-only)",
		"from", env.EnvelopeFrom,
		"to", env.EnvelopeTo,
		"trustScore", env.TrustScore,
		"trustLevel", env.TrustLevel,
	)
	var stored []StoredRecipient
	for _, rcpt := range env.EnvelopeTo {
		stored = append(stored, StoredRecipient{Recipient: rcpt})
	}
	return &DeliveryResult{Stored: stored}, nil
}

// Ping always succeeds for the log backend.
func (l *LogDeliveryBackend) Ping(_ context.Context) error {
	return nil
}

// EncodeRawMessage base64-encodes raw message bytes for the delivery envelope.
func EncodeRawMessage(data []byte) string {
	return base64.StdEncoding.EncodeToString(data)
}
