package smtpd

import (
	"testing"
)

func TestParseEmailPlainText(t *testing.T) {
	raw := []byte("From: Alice <alice@example.com>\r\n" +
		"To: bob@example.com\r\n" +
		"Subject: Hello\r\n" +
		"Message-ID: <msg001@example.com>\r\n" +
		"Date: Mon, 01 Jan 2024 12:00:00 +0000\r\n" +
		"\r\n" +
		"Hello, world!\r\n")

	parsed, err := ParseEmail(raw)
	if err != nil {
		t.Fatalf("ParseEmail: %v", err)
	}

	if parsed.From != "alice@example.com" {
		t.Errorf("From = %q, want alice@example.com", parsed.From)
	}
	if parsed.FromName != "Alice" {
		t.Errorf("FromName = %q, want Alice", parsed.FromName)
	}
	if len(parsed.To) != 1 || parsed.To[0] != "bob@example.com" {
		t.Errorf("To = %v, want [bob@example.com]", parsed.To)
	}
	if parsed.Subject != "Hello" {
		t.Errorf("Subject = %q, want Hello", parsed.Subject)
	}
	if parsed.MessageID != "msg001@example.com" {
		t.Errorf("MessageID = %q, want msg001@example.com", parsed.MessageID)
	}
	if parsed.TextBody != "Hello, world!\r\n" {
		t.Errorf("TextBody = %q", parsed.TextBody)
	}
}

func TestParseEmailMultipart(t *testing.T) {
	raw := []byte("From: alice@example.com\r\n" +
		"To: bob@example.com\r\n" +
		"Subject: Test\r\n" +
		"MIME-Version: 1.0\r\n" +
		"Content-Type: multipart/mixed; boundary=boundary1\r\n" +
		"\r\n" +
		"--boundary1\r\n" +
		"Content-Type: text/plain\r\n" +
		"\r\n" +
		"Plain text body\r\n" +
		"--boundary1\r\n" +
		"Content-Type: application/pdf\r\n" +
		"Content-Disposition: attachment; filename=\"doc.pdf\"\r\n" +
		"\r\n" +
		"PDF content here\r\n" +
		"--boundary1--\r\n")

	parsed, err := ParseEmail(raw)
	if err != nil {
		t.Fatalf("ParseEmail: %v", err)
	}

	if parsed.TextBody != "Plain text body" {
		t.Errorf("TextBody = %q, want 'Plain text body'", parsed.TextBody)
	}
	if len(parsed.Attachments) != 1 {
		t.Fatalf("Attachments = %d, want 1", len(parsed.Attachments))
	}
	if parsed.Attachments[0].Filename != "doc.pdf" {
		t.Errorf("Attachment filename = %q, want doc.pdf", parsed.Attachments[0].Filename)
	}
}

func TestParseEmailReferences(t *testing.T) {
	raw := []byte("From: alice@example.com\r\n" +
		"To: bob@example.com\r\n" +
		"Subject: Re: Thread\r\n" +
		"In-Reply-To: <parent@example.com>\r\n" +
		"References: <first@example.com> <parent@example.com>\r\n" +
		"\r\n" +
		"Reply body\r\n")

	parsed, err := ParseEmail(raw)
	if err != nil {
		t.Fatalf("ParseEmail: %v", err)
	}

	if parsed.InReplyTo != "parent@example.com" {
		t.Errorf("InReplyTo = %q, want parent@example.com", parsed.InReplyTo)
	}
	if len(parsed.References) != 2 {
		t.Errorf("References = %v, want 2 entries", parsed.References)
	}
}

func TestExtractIP(t *testing.T) {
	ip := ExtractIP("192.168.1.1:25")
	if ip == nil || ip.String() != "192.168.1.1" {
		t.Errorf("ExtractIP(192.168.1.1:25) = %v", ip)
	}

	ip = ExtractIP("10.0.0.1")
	if ip == nil || ip.String() != "10.0.0.1" {
		t.Errorf("ExtractIP(10.0.0.1) = %v", ip)
	}
}
