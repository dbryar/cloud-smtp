package smtpd

import (
	"mime"
	"mime/multipart"
	"net"
	"net/mail"
	"strings"
	"time"
)

// Attachment represents a parsed email attachment.
// Local to smtpd — no dependency on store.ParsedAttachment.
type Attachment struct {
	Filename    string
	ContentType string
	Content     []byte
}

// ParsedEmail holds the parsed components of a raw email message.
type ParsedEmail struct {
	From        string
	FromName    string
	To          []string
	CC          []string
	Subject     string
	Date        time.Time
	MessageID   string
	InReplyTo   string
	References  []string
	TextBody    string
	Attachments []Attachment
}

// ParseEmail parses raw email data into structured components.
func ParseEmail(data []byte) (*ParsedEmail, error) {
	msg, err := mail.ReadMessage(strings.NewReader(string(data)))
	if err != nil {
		return nil, err
	}

	parsed := &ParsedEmail{
		Subject:   msg.Header.Get("Subject"),
		MessageID: strings.Trim(msg.Header.Get("Message-ID"), "<>"),
		InReplyTo: strings.Trim(msg.Header.Get("In-Reply-To"), "<>"),
	}

	// Parse From
	if addrs, err := msg.Header.AddressList("From"); err == nil && len(addrs) > 0 {
		parsed.From = addrs[0].Address
		parsed.FromName = addrs[0].Name
	}

	// Parse To
	if addrs, err := msg.Header.AddressList("To"); err == nil {
		for _, a := range addrs {
			parsed.To = append(parsed.To, a.Address)
		}
	}

	// Parse CC
	if addrs, err := msg.Header.AddressList("Cc"); err == nil {
		for _, a := range addrs {
			parsed.CC = append(parsed.CC, a.Address)
		}
	}

	// Parse Date
	if dateStr := msg.Header.Get("Date"); dateStr != "" {
		if t, err := mail.ParseDate(dateStr); err == nil {
			parsed.Date = t
		}
	}
	if parsed.Date.IsZero() {
		parsed.Date = time.Now()
	}

	// Parse References
	if refs := msg.Header.Get("References"); refs != "" {
		for _, ref := range strings.Fields(refs) {
			parsed.References = append(parsed.References, strings.Trim(ref, "<>"))
		}
	}

	// Parse body (handle multipart and plain text)
	contentType := msg.Header.Get("Content-Type")
	if contentType == "" {
		contentType = "text/plain"
	}

	mediaType, params, _ := mime.ParseMediaType(contentType)

	switch {
	case strings.HasPrefix(mediaType, "multipart/"):
		parsed.TextBody, parsed.Attachments = parseMultipart(msg.Body, params["boundary"])
	default:
		body, err := readBody(msg.Body)
		if err == nil {
			parsed.TextBody = body
		}
	}

	return parsed, nil
}

func parseMultipart(body interface{ Read([]byte) (int, error) }, boundary string) (string, []Attachment) {
	if boundary == "" {
		b, _ := readBody(body)
		return b, nil
	}

	var textBody string
	var attachments []Attachment

	reader := multipart.NewReader(body, boundary)
	for {
		part, err := reader.NextPart()
		if err != nil {
			break
		}

		ct := part.Header.Get("Content-Type")
		mediaType, _, _ := mime.ParseMediaType(ct)
		disposition := part.Header.Get("Content-Disposition")

		content, err := readBodyBytes(part)
		if err != nil {
			continue
		}

		if strings.HasPrefix(mediaType, "text/plain") && textBody == "" && disposition == "" {
			textBody = string(content)
		} else if strings.HasPrefix(mediaType, "text/html") && textBody == "" && disposition == "" {
			textBody = string(content) // fallback to HTML if no plain text
		} else if len(content) > 0 {
			filename := part.FileName()
			if filename == "" {
				filename = "attachment"
			}
			attachments = append(attachments, Attachment{
				Filename:    filename,
				ContentType: mediaType,
				Content:     content,
			})
		}

		part.Close()
	}

	return textBody, attachments
}

func readBody(r interface{ Read([]byte) (int, error) }) (string, error) {
	data, err := readBodyBytes(r)
	if err != nil {
		return "", err
	}
	return string(data), nil
}

func readBodyBytes(r interface{ Read([]byte) (int, error) }) ([]byte, error) {
	var buf []byte
	tmp := make([]byte, 4096)
	for {
		n, err := r.Read(tmp)
		if n > 0 {
			buf = append(buf, tmp[:n]...)
		}
		if err != nil {
			break
		}
	}
	return buf, nil
}

// ExtractIP parses an IP address from a remote address string.
func ExtractIP(remoteAddr string) net.IP {
	host, _, err := net.SplitHostPort(remoteAddr)
	if err != nil {
		return net.ParseIP(remoteAddr)
	}
	return net.ParseIP(host)
}
