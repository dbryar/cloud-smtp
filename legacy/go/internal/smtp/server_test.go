package smtp

import (
	"bufio"
	"context"
	"fmt"
	"io"
	"log/slog"
	"net"
	"strings"
	"sync"
	"testing"
	"time"
)

type mockHandler struct {
	mu       sync.Mutex
	messages []*InboundMessage
}

func (m *mockHandler) HandleMessage(_ context.Context, msg *InboundMessage) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.messages = append(m.messages, msg)
	return nil
}

type mockValidator struct{}

func (m *mockValidator) ValidateRecipient(_ context.Context, addr string) error {
	if strings.HasSuffix(addr, "@unknown.com") {
		return fmt.Errorf("unknown recipient")
	}
	return nil
}

func startTestServer(t *testing.T) (*Server, string, *mockHandler) {
	t.Helper()
	handler := &mockHandler{}
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))

	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	addr := ln.Addr().String()
	ln.Close()

	srv := NewServer(ServerConfig{
		ListenAddr:   addr,
		Domain:       "test.local",
		ReadTimeout:  5 * time.Second,
		WriteTimeout: 5 * time.Second,
	}, handler, &mockValidator{}, logger)

	go srv.ListenAndServe()
	time.Sleep(50 * time.Millisecond)

	return srv, addr, handler
}

func dialSMTP(t *testing.T, addr string) (net.Conn, *bufio.Reader) {
	t.Helper()
	conn, err := net.DialTimeout("tcp", addr, 2*time.Second)
	if err != nil {
		t.Fatal(err)
	}
	reader := bufio.NewReader(conn)
	// Read greeting
	line, _ := reader.ReadString('\n')
	if !strings.HasPrefix(line, "220") {
		t.Fatalf("expected 220 greeting, got: %s", line)
	}
	return conn, reader
}

func sendCmd(conn net.Conn, reader *bufio.Reader, cmd string) string {
	fmt.Fprintf(conn, "%s\r\n", cmd)
	line, _ := reader.ReadString('\n')
	return strings.TrimSpace(line)
}

func sendCmdMulti(conn net.Conn, reader *bufio.Reader, cmd string) []string {
	fmt.Fprintf(conn, "%s\r\n", cmd)
	var lines []string
	for {
		line, _ := reader.ReadString('\n')
		line = strings.TrimSpace(line)
		lines = append(lines, line)
		if len(line) < 4 || line[3] != '-' {
			break
		}
	}
	return lines
}

func TestSMTPSession_FullFlow(t *testing.T) {
	srv, addr, handler := startTestServer(t)
	defer srv.Close()

	conn, reader := dialSMTP(t, addr)
	defer conn.Close()

	// EHLO
	lines := sendCmdMulti(conn, reader, "EHLO client.test")
	if !strings.HasPrefix(lines[0], "250") {
		t.Fatalf("EHLO: %v", lines)
	}

	// MAIL FROM
	resp := sendCmd(conn, reader, "MAIL FROM:<alice@example.com>")
	if !strings.HasPrefix(resp, "250") {
		t.Fatalf("MAIL: %s", resp)
	}

	// RCPT TO
	resp = sendCmd(conn, reader, "RCPT TO:<bob@example.com>")
	if !strings.HasPrefix(resp, "250") {
		t.Fatalf("RCPT: %s", resp)
	}

	// DATA
	resp = sendCmd(conn, reader, "DATA")
	if !strings.HasPrefix(resp, "354") {
		t.Fatalf("DATA: %s", resp)
	}

	fmt.Fprintf(conn, "Subject: Test\r\n\r\nHello\r\n.\r\n")
	resp, _ = reader.ReadString('\n')
	resp = strings.TrimSpace(resp)
	if !strings.HasPrefix(resp, "250") {
		t.Fatalf("DATA end: %s", resp)
	}

	// QUIT
	sendCmd(conn, reader, "QUIT")

	handler.mu.Lock()
	defer handler.mu.Unlock()
	if len(handler.messages) != 1 {
		t.Fatalf("messages = %d", len(handler.messages))
	}
	msg := handler.messages[0]
	if msg.MailFrom != "alice@example.com" {
		t.Fatalf("MailFrom = %s", msg.MailFrom)
	}
	if len(msg.RcptTo) != 1 || msg.RcptTo[0] != "bob@example.com" {
		t.Fatalf("RcptTo = %v", msg.RcptTo)
	}
}

func TestSMTPSession_InvalidRecipient(t *testing.T) {
	srv, addr, _ := startTestServer(t)
	defer srv.Close()

	conn, reader := dialSMTP(t, addr)
	defer conn.Close()

	sendCmdMulti(conn, reader, "EHLO test")
	sendCmd(conn, reader, "MAIL FROM:<sender@example.com>")

	resp := sendCmd(conn, reader, "RCPT TO:<user@unknown.com>")
	if !strings.HasPrefix(resp, "550") {
		t.Fatalf("expected 550 for unknown recipient, got: %s", resp)
	}
}

func TestSMTPSession_OutOfOrder(t *testing.T) {
	srv, addr, _ := startTestServer(t)
	defer srv.Close()

	conn, reader := dialSMTP(t, addr)
	defer conn.Close()

	// MAIL without EHLO
	resp := sendCmd(conn, reader, "MAIL FROM:<test@example.com>")
	if !strings.HasPrefix(resp, "503") {
		t.Fatalf("expected 503, got: %s", resp)
	}

	// DATA without RCPT
	sendCmdMulti(conn, reader, "EHLO test")
	sendCmd(conn, reader, "MAIL FROM:<test@example.com>")
	resp = sendCmd(conn, reader, "DATA")
	if !strings.HasPrefix(resp, "503") {
		t.Fatalf("expected 503 for DATA without RCPT, got: %s", resp)
	}
}

func TestSMTPSession_RSET(t *testing.T) {
	srv, addr, _ := startTestServer(t)
	defer srv.Close()

	conn, reader := dialSMTP(t, addr)
	defer conn.Close()

	sendCmdMulti(conn, reader, "EHLO test")
	sendCmd(conn, reader, "MAIL FROM:<test@example.com>")
	resp := sendCmd(conn, reader, "RSET")
	if !strings.HasPrefix(resp, "250") {
		t.Fatalf("RSET: %s", resp)
	}

	// After RSET, DATA should fail
	resp = sendCmd(conn, reader, "DATA")
	if !strings.HasPrefix(resp, "503") {
		t.Fatalf("expected 503 after RSET, got: %s", resp)
	}
}

func TestSMTPSession_NOOP(t *testing.T) {
	srv, addr, _ := startTestServer(t)
	defer srv.Close()

	conn, reader := dialSMTP(t, addr)
	defer conn.Close()

	resp := sendCmd(conn, reader, "NOOP")
	if !strings.HasPrefix(resp, "250") {
		t.Fatalf("NOOP: %s", resp)
	}
}

func TestSMTPSession_VRFY(t *testing.T) {
	srv, addr, _ := startTestServer(t)
	defer srv.Close()

	conn, reader := dialSMTP(t, addr)
	defer conn.Close()

	resp := sendCmd(conn, reader, "VRFY user")
	if !strings.HasPrefix(resp, "502") {
		t.Fatalf("VRFY: %s", resp)
	}
}

func TestExtractAddress(t *testing.T) {
	tests := []struct {
		input, prefix, want string
	}{
		{"FROM:<alice@example.com>", "FROM:", "alice@example.com"},
		{"from:<bob@test.com>", "FROM:", "bob@test.com"},
		{"FROM: alice@example.com", "FROM:", "alice@example.com"},
		{"TO:<recipient@domain.com>", "TO:", "recipient@domain.com"},
		{"FROM:<invalid>", "FROM:", ""},
		{"BADPREFIX:<a@b.com>", "FROM:", ""},
	}
	for _, tt := range tests {
		got := extractAddress(tt.input, tt.prefix)
		if got != tt.want {
			t.Errorf("extractAddress(%q, %q) = %q, want %q", tt.input, tt.prefix, got, tt.want)
		}
	}
}

func TestEHLOCapabilities(t *testing.T) {
	srv, addr, _ := startTestServer(t)
	defer srv.Close()

	conn, reader := dialSMTP(t, addr)
	defer conn.Close()

	lines := sendCmdMulti(conn, reader, "EHLO test.client")
	joined := strings.Join(lines, " ")
	if !strings.Contains(joined, "SIZE") {
		t.Error("missing SIZE capability")
	}
	if !strings.Contains(joined, "8BITMIME") {
		t.Error("missing 8BITMIME capability")
	}
	if !strings.Contains(joined, "ENHANCEDSTATUSCODES") {
		t.Error("missing ENHANCEDSTATUSCODES capability")
	}
	if !strings.Contains(joined, "SMTPUTF8") {
		t.Error("missing SMTPUTF8 capability")
	}
}
