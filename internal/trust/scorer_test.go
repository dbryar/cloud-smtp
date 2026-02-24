package trust

import (
	"context"
	"net"
	"testing"

	"github.com/google/uuid"
)

type mockTrustDB struct {
	senderScores map[string]float64
	domainScores map[string]float64
	ipScores     map[string]float64
	blocked      map[string]bool
	allowed      map[string]bool
}

func newMockTrustDB() *mockTrustDB {
	return &mockTrustDB{
		senderScores: make(map[string]float64),
		domainScores: make(map[string]float64),
		ipScores:     make(map[string]float64),
		blocked:      make(map[string]bool),
		allowed:      make(map[string]bool),
	}
}

func (m *mockTrustDB) GetSenderScore(_ context.Context, email string) (float64, error) {
	return m.senderScores[email], nil
}
func (m *mockTrustDB) GetDomainScore(_ context.Context, domain string) (float64, error) {
	return m.domainScores[domain], nil
}
func (m *mockTrustDB) GetIPScore(_ context.Context, ip net.IP) (float64, error) {
	return m.ipScores[ip.String()], nil
}
func (m *mockTrustDB) IsUserBlocked(_ context.Context, email string) (bool, error) {
	return m.blocked[email], nil
}
func (m *mockTrustDB) IsUserAllowed(_ context.Context, email string) (bool, error) {
	return m.allowed[email], nil
}

func TestScorer_AllPass(t *testing.T) {
	db := newMockTrustDB()
	db.ipScores["1.2.3.4"] = 80
	db.domainScores["example.com"] = 90
	db.senderScores["alice@example.com"] = 85

	s := NewScorer(db)
	ctx := context.Background()
	result, err := s.Calculate(ctx, &InboundContext{
		MailboxID:   uuid.New(),
		RemoteIP:    net.ParseIP("1.2.3.4"),
		FromAddress: "alice@example.com",
		FromDomain:  "example.com",
		SPFResult:   "pass",
		DKIMResult:  "pass",
		DMARCResult: "pass",
	})
	if err != nil {
		t.Fatal(err)
	}

	// IP 80*0.20=16, Domain 90*0.25=22.5, Auth 100*0.25=25, Sender 85*0.20=17, Override 50*0.10=5 = 85.5
	if result.Score < 80 {
		t.Fatalf("score = %f, expected >= 80", result.Score)
	}
	if result.Level != LevelVerified {
		t.Fatalf("level = %s, want verified", result.Level)
	}
}

func TestScorer_NoAuth(t *testing.T) {
	db := newMockTrustDB()
	db.ipScores["1.2.3.4"] = 50
	db.domainScores["sketchy.com"] = 30
	db.senderScores["spam@sketchy.com"] = 20

	s := NewScorer(db)
	result, _ := s.Calculate(context.Background(), &InboundContext{
		MailboxID:   uuid.New(),
		RemoteIP:    net.ParseIP("1.2.3.4"),
		FromAddress: "spam@sketchy.com",
		FromDomain:  "sketchy.com",
		SPFResult:   "fail",
		DKIMResult:  "fail",
		DMARCResult: "fail",
	})

	// IP 50*0.20=10, Domain 30*0.25=7.5, Auth 0*0.25=0, Sender 20*0.20=4, Override 50*0.10=5 = 26.5
	if result.Score >= 40 {
		t.Fatalf("score = %f, expected < 40 for suspicious sender", result.Score)
	}
}

func TestScorer_UserBlocked(t *testing.T) {
	db := newMockTrustDB()
	db.blocked["blocked@example.com"] = true

	s := NewScorer(db)
	result, _ := s.Calculate(context.Background(), &InboundContext{
		FromAddress: "blocked@example.com",
	})

	if result.Score != 0 {
		t.Fatalf("score = %f, want 0 for blocked", result.Score)
	}
	if result.Level != LevelBlocked {
		t.Fatalf("level = %s, want blocked", result.Level)
	}
}

func TestScorer_UserAllowed(t *testing.T) {
	db := newMockTrustDB()
	db.allowed["friend@example.com"] = true

	s := NewScorer(db)
	result, _ := s.Calculate(context.Background(), &InboundContext{
		FromAddress: "friend@example.com",
	})

	if result.Score != 100 {
		t.Fatalf("score = %f, want 100 for allowed", result.Score)
	}
	if result.Level != LevelVerified {
		t.Fatalf("level = %s, want verified", result.Level)
	}
}

func TestScorer_Signals(t *testing.T) {
	db := newMockTrustDB()
	s := NewScorer(db)
	result, _ := s.Calculate(context.Background(), &InboundContext{
		MailboxID:   uuid.New(),
		RemoteIP:    net.ParseIP("10.0.0.1"),
		FromAddress: "new@new.com",
		FromDomain:  "new.com",
		SPFResult:   "pass",
		DKIMResult:  "none",
		DMARCResult: "none",
	})

	if len(result.Signals) != 5 {
		t.Fatalf("expected 5 signals, got %d", len(result.Signals))
	}
}

func TestCalculateAuthScore(t *testing.T) {
	tests := []struct {
		spf, dkim, dmarc string
		want             float64
	}{
		{"pass", "pass", "pass", 100},
		{"pass", "pass", "fail", 66},
		{"fail", "fail", "fail", 0},
		{"pass", "none", "none", 33},
	}
	for _, tt := range tests {
		got := calculateAuthScore(tt.spf, tt.dkim, tt.dmarc)
		if got != tt.want {
			t.Errorf("auth(%s,%s,%s) = %f, want %f", tt.spf, tt.dkim, tt.dmarc, got, tt.want)
		}
	}
}

func TestScoreToLevel(t *testing.T) {
	tests := []struct {
		score float64
		want  Level
	}{
		{95, LevelVerified},
		{80, LevelVerified},
		{70, LevelTrusted},
		{50, LevelNeutral},
		{30, LevelSuspicious},
		{10, LevelBlocked},
		{0, LevelBlocked},
	}
	for _, tt := range tests {
		got := scoreToLevel(tt.score)
		if got != tt.want {
			t.Errorf("scoreToLevel(%f) = %s, want %s", tt.score, got, tt.want)
		}
	}
}
