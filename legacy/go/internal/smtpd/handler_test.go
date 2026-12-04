package smtpd

import (
	"context"
	"log/slog"
	"net"
	"os"
	"testing"
	"time"

	smtpserver "github.com/dbryar/cloud-smtp/internal/smtp"
	"github.com/dbryar/cloud-smtp/internal/trust"
)

// mockTrustDB returns configurable scores for testing.
type mockTrustDB struct {
	senderScore float64
	domainScore float64
	ipScore     float64
	blocked     bool
	allowed     bool
}

func (m *mockTrustDB) GetSenderScore(_ context.Context, _ string) (float64, error) {
	return m.senderScore, nil
}
func (m *mockTrustDB) GetDomainScore(_ context.Context, _ string) (float64, error) {
	return m.domainScore, nil
}
func (m *mockTrustDB) GetIPScore(_ context.Context, _ net.IP) (float64, error) {
	return m.ipScore, nil
}
func (m *mockTrustDB) IsUserBlocked(_ context.Context, _ string) (bool, error) {
	return m.blocked, nil
}
func (m *mockTrustDB) IsUserAllowed(_ context.Context, _ string) (bool, error) {
	return m.allowed, nil
}

// mockDeliveryBackend records deliveries.
type mockDeliveryBackend struct {
	deliveries []*DeliveryEnvelope
	failNext   bool
}

func (m *mockDeliveryBackend) Deliver(_ context.Context, env *DeliveryEnvelope) (*DeliveryResult, error) {
	if m.failNext {
		return nil, context.DeadlineExceeded
	}
	m.deliveries = append(m.deliveries, env)
	var stored []StoredRecipient
	for _, rcpt := range env.EnvelopeTo {
		stored = append(stored, StoredRecipient{Recipient: rcpt, MessageID: 1})
	}
	return &DeliveryResult{Stored: stored}, nil
}

func (m *mockDeliveryBackend) Ping(_ context.Context) error { return nil }

func TestInboundHandlerBasicFlow(t *testing.T) {
	logger := slog.New(slog.NewJSONHandler(os.Stderr, nil))
	trustDB := &mockTrustDB{senderScore: 50, domainScore: 50, ipScore: 50}
	scorer := trust.NewScorer(trustDB)
	delivery := &mockDeliveryBackend{}

	handler := NewInboundHandler(scorer, delivery, logger)

	msg := &smtpserver.InboundMessage{
		RemoteAddr: "192.168.1.1:25",
		MailFrom:   "alice@example.com",
		RcptTo:     []string{"bob@test.com"},
		Data: []byte("From: alice@example.com\r\n" +
			"To: bob@test.com\r\n" +
			"Subject: Test\r\n" +
			"\r\n" +
			"Hello!\r\n"),
		ReceivedAt: time.Now(),
	}

	err := handler.HandleMessage(context.Background(), msg)
	if err != nil {
		t.Fatalf("HandleMessage: %v", err)
	}

	if len(delivery.deliveries) != 1 {
		t.Fatalf("deliveries = %d, want 1", len(delivery.deliveries))
	}

	env := delivery.deliveries[0]
	if env.EnvelopeFrom != "alice@example.com" {
		t.Errorf("EnvelopeFrom = %q", env.EnvelopeFrom)
	}
	if env.TrustScore <= 0 {
		t.Errorf("TrustScore = %f, should be > 0", env.TrustScore)
	}
	if env.RawMessage == "" {
		t.Error("RawMessage should not be empty")
	}
}

func TestInboundHandlerBlockedSender(t *testing.T) {
	logger := slog.New(slog.NewJSONHandler(os.Stderr, nil))
	trustDB := &mockTrustDB{blocked: true}
	scorer := trust.NewScorer(trustDB)
	delivery := &mockDeliveryBackend{}

	handler := NewInboundHandler(scorer, delivery, logger)

	msg := &smtpserver.InboundMessage{
		RemoteAddr: "192.168.1.1:25",
		MailFrom:   "spammer@evil.com",
		RcptTo:     []string{"bob@test.com"},
		Data: []byte("From: spammer@evil.com\r\n" +
			"To: bob@test.com\r\n" +
			"Subject: Spam\r\n" +
			"\r\n" +
			"Buy now!\r\n"),
		ReceivedAt: time.Now(),
	}

	err := handler.HandleMessage(context.Background(), msg)
	if err == nil {
		t.Fatal("expected error for blocked sender")
	}
	if len(delivery.deliveries) != 0 {
		t.Error("no delivery should have been attempted for blocked sender")
	}
}

func TestInboundHandlerDeliveryFailure(t *testing.T) {
	logger := slog.New(slog.NewJSONHandler(os.Stderr, nil))
	trustDB := &mockTrustDB{senderScore: 50, domainScore: 50, ipScore: 50}
	scorer := trust.NewScorer(trustDB)
	delivery := &mockDeliveryBackend{failNext: true}

	handler := NewInboundHandler(scorer, delivery, logger)

	msg := &smtpserver.InboundMessage{
		RemoteAddr: "192.168.1.1:25",
		MailFrom:   "alice@example.com",
		RcptTo:     []string{"bob@test.com"},
		Data: []byte("From: alice@example.com\r\n" +
			"To: bob@test.com\r\n" +
			"Subject: Test\r\n" +
			"\r\n" +
			"Hello!\r\n"),
		ReceivedAt: time.Now(),
	}

	err := handler.HandleMessage(context.Background(), msg)
	if err == nil {
		t.Fatal("expected error on delivery failure")
	}
}
