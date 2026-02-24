// Package smtp implements the inbound SMTP gateway.
package smtp

import (
	"context"
	"crypto/tls"
	"fmt"
	"io"
	"log/slog"
	"net"
	"strings"
	"sync"
	"time"
)

// MaxMessageSize is the maximum message size (26MB).
const MaxMessageSize = 26 * 1024 * 1024

// ServerConfig holds SMTP server configuration.
type ServerConfig struct {
	ListenAddr   string
	Domain       string
	TLSConfig    *tls.Config
	ReadTimeout  time.Duration
	WriteTimeout time.Duration
	MaxRecipients int
}

// MessageHandler processes accepted messages.
type MessageHandler interface {
	HandleMessage(ctx context.Context, msg *InboundMessage) error
}

// RecipientValidator checks if a recipient is valid.
type RecipientValidator interface {
	ValidateRecipient(ctx context.Context, address string) error
}

// Filter is a pre-acceptance filter in the SMTP pipeline (runs at MAIL FROM).
type Filter interface {
	Name() string
	Check(ctx context.Context, session *Session) error
}

// FilterAction represents the action a filter wants to take.
type FilterAction int

const (
	FilterContinue FilterAction = iota // Allow — continue pipeline
	FilterDefer                        // Temporary rejection (450)
	FilterReject                       // Permanent rejection (550)
)

// FilterResult is a structured result from an RCPT filter.
type FilterResult struct {
	Action  FilterAction
	Code    int    // SMTP response code (450, 550, etc.)
	Message string // SMTP enhanced status text
}

// RCPTFilter runs at RCPT TO time, BEFORE recipient validation (anti-oracle).
type RCPTFilter interface {
	Name() string
	CheckRCPT(ctx context.Context, session *Session, rcptTo string) (*FilterResult, error)
}

// InboundMessage represents an accepted inbound message.
type InboundMessage struct {
	RemoteAddr string
	TLSState   *tls.ConnectionState
	MailFrom   string
	RcptTo     []string
	Data       []byte
	ReceivedAt time.Time
}

// Server is the SMTP server.
type Server struct {
	config      ServerConfig
	handler     MessageHandler
	validator   RecipientValidator
	filters     []Filter
	rcptFilters []RCPTFilter
	logger      *slog.Logger
	listener    net.Listener
	mu          sync.Mutex
	sessions    map[*Session]struct{}
	closed      bool
}

// NewServer creates a new SMTP server.
func NewServer(config ServerConfig, handler MessageHandler, validator RecipientValidator, logger *slog.Logger) *Server {
	if config.ReadTimeout == 0 {
		config.ReadTimeout = 5 * time.Minute
	}
	if config.WriteTimeout == 0 {
		config.WriteTimeout = 5 * time.Minute
	}
	if config.MaxRecipients == 0 {
		config.MaxRecipients = 100
	}
	return &Server{
		config:    config,
		handler:   handler,
		validator: validator,
		logger:    logger,
		sessions:  make(map[*Session]struct{}),
	}
}

// AddFilter adds a MAIL FROM filter to the pipeline.
func (s *Server) AddFilter(f Filter) {
	s.filters = append(s.filters, f)
}

// AddRCPTFilter adds a RCPT TO filter. RCPT filters run before recipient
// validation to prevent oracle attacks (sender learns nothing about whether
// a recipient exists based on the gate response).
func (s *Server) AddRCPTFilter(f RCPTFilter) {
	s.rcptFilters = append(s.rcptFilters, f)
}

// ListenAndServe starts the SMTP server.
func (s *Server) ListenAndServe() error {
	ln, err := net.Listen("tcp", s.config.ListenAddr)
	if err != nil {
		return fmt.Errorf("smtp listen: %w", err)
	}
	s.listener = ln
	s.logger.Info("smtp server listening", "addr", s.config.ListenAddr)

	for {
		conn, err := ln.Accept()
		if err != nil {
			s.mu.Lock()
			closed := s.closed
			s.mu.Unlock()
			if closed {
				return nil
			}
			s.logger.Error("accept error", "error", err)
			continue
		}
		go s.handleConn(conn)
	}
}

// Close shuts down the server gracefully.
func (s *Server) Close() error {
	s.mu.Lock()
	s.closed = true
	s.mu.Unlock()

	if s.listener != nil {
		s.listener.Close()
	}

	s.mu.Lock()
	for sess := range s.sessions {
		sess.Close()
	}
	s.mu.Unlock()
	return nil
}

func (s *Server) handleConn(conn net.Conn) {
	sess := newSession(conn, s)

	s.mu.Lock()
	s.sessions[sess] = struct{}{}
	s.mu.Unlock()

	defer func() {
		s.mu.Lock()
		delete(s.sessions, sess)
		s.mu.Unlock()
		conn.Close()
	}()

	sess.serve()
}

// Session represents an SMTP session.
type Session struct {
	conn     net.Conn
	server   *Server
	state    sessionState
	mailFrom string
	rcptTo   []string
	ehlo     string
	tls      bool
	tlsState *tls.ConnectionState
}

type sessionState int

const (
	stateNew sessionState = iota
	stateHelo
	stateMail
	stateRcpt
	stateData
)

func newSession(conn net.Conn, server *Server) *Session {
	s := &Session{conn: conn, server: server, state: stateNew}
	if _, ok := conn.(*tls.Conn); ok {
		s.tls = true
		tlsConn := conn.(*tls.Conn)
		state := tlsConn.ConnectionState()
		s.tlsState = &state
	}
	return s
}

// Close closes the session connection.
func (s *Session) Close() {
	s.conn.Close()
}

// RemoteAddr returns the remote address of the session.
func (s *Session) RemoteAddr() string {
	return s.conn.RemoteAddr().String()
}

// EHLOHostname returns the EHLO/HELO hostname sent by the client.
func (s *Session) EHLOHostname() string {
	return s.ehlo
}

// MailFrom returns the MAIL FROM address.
func (s *Session) MailFrom() string {
	return s.mailFrom
}

func (s *Session) serve() {
	s.writeLine("220 %s ESMTP Mail-Less", s.server.config.Domain)

	for {
		s.conn.SetReadDeadline(time.Now().Add(s.server.config.ReadTimeout))
		line, err := s.readLine()
		if err != nil {
			return
		}

		cmd, arg := s.parseCommand(line)
		switch strings.ToUpper(cmd) {
		case "EHLO":
			s.handleEHLO(arg)
		case "HELO":
			s.handleHELO(arg)
		case "MAIL":
			s.handleMAIL(arg)
		case "RCPT":
			s.handleRCPT(arg)
		case "DATA":
			s.handleDATA()
		case "RSET":
			s.handleRSET()
		case "NOOP":
			s.writeLine("250 OK")
		case "QUIT":
			s.writeLine("221 Bye")
			return
		case "STARTTLS":
			if !s.handleSTARTTLS() {
				return
			}
		case "VRFY", "EXPN":
			s.writeLine("502 Command not implemented")
		default:
			s.writeLine("500 Unrecognized command")
		}
	}
}

func (s *Session) handleEHLO(arg string) {
	s.ehlo = arg
	s.state = stateHelo
	s.writeLine("250-%s", s.server.config.Domain)
	s.writeLine("250-SIZE %d", MaxMessageSize)
	s.writeLine("250-8BITMIME")
	if !s.tls && s.server.config.TLSConfig != nil {
		s.writeLine("250-STARTTLS")
	}
	s.writeLine("250-ENHANCEDSTATUSCODES")
	s.writeLine("250 SMTPUTF8")
}

func (s *Session) handleHELO(arg string) {
	s.ehlo = arg
	s.state = stateHelo
	s.writeLine("250 %s", s.server.config.Domain)
}

func (s *Session) handleMAIL(arg string) {
	if s.state < stateHelo {
		s.writeLine("503 Send EHLO/HELO first")
		return
	}
	addr := extractAddress(arg, "FROM:")
	if addr == "" {
		s.writeLine("501 Bad sender address")
		return
	}

	// Run filters
	ctx := context.Background()
	for _, f := range s.server.filters {
		if err := f.Check(ctx, s); err != nil {
			s.writeLine("550 %s", err.Error())
			return
		}
	}

	s.mailFrom = addr
	s.rcptTo = nil
	s.state = stateMail
	s.writeLine("250 OK")
}

func (s *Session) handleRCPT(arg string) {
	if s.state < stateMail {
		s.writeLine("503 Send MAIL first")
		return
	}
	addr := extractAddress(arg, "TO:")
	if addr == "" {
		s.writeLine("501 Bad recipient address")
		return
	}
	if len(s.rcptTo) >= s.server.config.MaxRecipients {
		s.writeLine("452 Too many recipients")
		return
	}

	// Run RCPT filters BEFORE recipient validation (anti-oracle).
	ctx := context.Background()
	for _, f := range s.server.rcptFilters {
		result, err := f.CheckRCPT(ctx, s, addr)
		if err != nil {
			s.writeLine("451 Temporary service error")
			return
		}
		if result != nil && result.Action != FilterContinue {
			s.writeLine("%d %s", result.Code, result.Message)
			return
		}
	}

	if err := s.server.validator.ValidateRecipient(ctx, addr); err != nil {
		s.writeLine("550 %s", err.Error())
		return
	}

	s.rcptTo = append(s.rcptTo, addr)
	s.state = stateRcpt
	s.writeLine("250 OK")
}

func (s *Session) handleDATA() {
	if s.state < stateRcpt {
		s.writeLine("503 Send RCPT first")
		return
	}
	s.writeLine("354 Start mail input; end with <CRLF>.<CRLF>")

	s.conn.SetReadDeadline(time.Now().Add(3 * time.Minute))
	data, err := s.readData()
	if err != nil {
		s.writeLine("451 Error reading data")
		return
	}
	if len(data) > MaxMessageSize {
		s.writeLine("552 Message too large")
		s.reset()
		return
	}

	msg := &InboundMessage{
		RemoteAddr: s.conn.RemoteAddr().String(),
		TLSState:   s.tlsState,
		MailFrom:   s.mailFrom,
		RcptTo:     s.rcptTo,
		Data:       data,
		ReceivedAt: time.Now(),
	}

	ctx := context.Background()
	if err := s.server.handler.HandleMessage(ctx, msg); err != nil {
		s.server.logger.Error("handle message failed", "error", err)
		s.writeLine("451 Temporary failure")
	} else {
		s.writeLine("250 OK")
	}
	s.reset()
}

func (s *Session) handleRSET() {
	s.reset()
	s.writeLine("250 OK")
}

func (s *Session) handleSTARTTLS() bool {
	if s.tls {
		s.writeLine("503 Already using TLS")
		return true
	}
	if s.server.config.TLSConfig == nil {
		s.writeLine("454 TLS not available")
		return true
	}
	s.writeLine("220 Ready to start TLS")

	tlsConn := tls.Server(s.conn, s.server.config.TLSConfig)
	if err := tlsConn.Handshake(); err != nil {
		s.server.logger.Error("tls handshake failed", "error", err)
		return false
	}

	s.conn = tlsConn
	s.tls = true
	state := tlsConn.ConnectionState()
	s.tlsState = &state
	s.reset()
	return true
}

func (s *Session) reset() {
	s.mailFrom = ""
	s.rcptTo = nil
	if s.state > stateHelo {
		s.state = stateHelo
	}
}

func (s *Session) writeLine(format string, args ...any) {
	msg := fmt.Sprintf(format, args...)
	s.conn.SetWriteDeadline(time.Now().Add(s.server.config.WriteTimeout))
	fmt.Fprintf(s.conn, "%s\r\n", msg)
}

func (s *Session) readLine() (string, error) {
	buf := make([]byte, 0, 512)
	one := make([]byte, 1)
	for {
		_, err := s.conn.Read(one)
		if err != nil {
			return "", err
		}
		buf = append(buf, one[0])
		if len(buf) >= 2 && buf[len(buf)-2] == '\r' && buf[len(buf)-1] == '\n' {
			return string(buf[:len(buf)-2]), nil
		}
		if len(buf) > 512 {
			return "", fmt.Errorf("line too long")
		}
	}
}

func (s *Session) readData() ([]byte, error) {
	var buf []byte
	one := make([]byte, 1)
	for {
		_, err := s.conn.Read(one)
		if err != nil {
			if err == io.EOF {
				return buf, nil
			}
			return nil, err
		}
		buf = append(buf, one[0])
		if len(buf) >= 5 {
			end := buf[len(buf)-5:]
			if end[0] == '\r' && end[1] == '\n' && end[2] == '.' && end[3] == '\r' && end[4] == '\n' {
				return buf[:len(buf)-5], nil
			}
		}
		if len(buf) > MaxMessageSize+1024 {
			return buf, nil
		}
	}
}

func (s *Session) parseCommand(line string) (string, string) {
	parts := strings.SplitN(line, " ", 2)
	if len(parts) == 1 {
		return parts[0], ""
	}
	return parts[0], parts[1]
}

// extractAddress extracts an email address from a MAIL/RCPT parameter.
func extractAddress(arg, prefix string) string {
	arg = strings.TrimSpace(arg)
	upper := strings.ToUpper(arg)
	if !strings.HasPrefix(upper, prefix) {
		return ""
	}
	arg = arg[len(prefix):]
	arg = strings.TrimSpace(arg)
	if strings.HasPrefix(arg, "<") && strings.HasSuffix(arg, ">") {
		arg = arg[1 : len(arg)-1]
	}
	if !strings.Contains(arg, "@") {
		return ""
	}
	return arg
}
