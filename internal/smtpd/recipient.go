package smtpd

import (
	"bufio"
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"
)

// RecipientValidator checks whether an address is deliverable.
// It implements smtp.RecipientValidator.
type RecipientValidator struct {
	backends []recipientBackend
	domains  map[string]bool // fast domain check
}

type recipientBackend interface {
	Validate(ctx context.Context, address string) (bool, error)
}

// NewRecipientValidator creates a validator from config, trying backends in order.
func NewRecipientValidator(cfg RecipientsCfg, domains []string) (*RecipientValidator, error) {
	domainMap := make(map[string]bool, len(domains))
	for _, d := range domains {
		domainMap[strings.ToLower(d)] = true
	}

	v := &RecipientValidator{domains: domainMap}

	for _, name := range cfg.Backends {
		switch name {
		case "static":
			sb, err := newStaticBackend(cfg.Static.MapFile)
			if err != nil {
				return nil, fmt.Errorf("static backend: %w", err)
			}
			v.backends = append(v.backends, sb)
		case "db":
			if cfg.DB.ConnectionStringRef == "" {
				return nil, fmt.Errorf("db backend: connection_string_ref required")
			}
			db, err := sql.Open("pgx", cfg.DB.ConnectionStringRef)
			if err != nil {
				return nil, fmt.Errorf("db backend: %w", err)
			}
			query := cfg.DB.Query
			if query == "" {
				query = "SELECT 1 FROM addresses a JOIN domains d ON a.domain_id = d.id WHERE d.name = $1 AND a.local_part = $2 LIMIT 1"
			}
			v.backends = append(v.backends, &dbBackend{db: db, query: query})
		case "api":
			timeout := time.Duration(cfg.API.TimeoutSecs) * time.Second
			if timeout == 0 {
				timeout = 5 * time.Second
			}
			v.backends = append(v.backends, &apiBackend{
				url:    cfg.API.URL,
				secret: cfg.API.SecretRef,
				client: &http.Client{Timeout: timeout},
			})
		default:
			return nil, fmt.Errorf("unknown recipient backend: %s", name)
		}
	}

	return v, nil
}

// ValidateRecipient checks if a recipient address is deliverable.
// Returns nil on success, error on rejection.
func (v *RecipientValidator) ValidateRecipient(ctx context.Context, address string) error {
	// Check domain first
	parts := strings.SplitN(address, "@", 2)
	if len(parts) != 2 {
		return fmt.Errorf("invalid address")
	}
	if !v.domains[strings.ToLower(parts[1])] {
		return fmt.Errorf("550 domain not handled: %s", parts[1])
	}

	// Try each backend in order; first match wins
	for _, b := range v.backends {
		exists, err := b.Validate(ctx, address)
		if err != nil {
			// Backend error — fall through to next
			continue
		}
		if exists {
			return nil
		}
	}

	return fmt.Errorf("550 unknown recipient: %s", address)
}

// --- Static map backend ---

type staticBackend struct {
	mu       sync.RWMutex
	mapFile  string
	addrs    map[string]bool // exact addresses
	catchAll map[string]bool // domain catch-alls
}

func newStaticBackend(mapFile string) (*staticBackend, error) {
	sb := &staticBackend{mapFile: mapFile}
	if err := sb.load(); err != nil {
		return nil, err
	}
	return sb, nil
}

func (sb *staticBackend) load() error {
	f, err := os.Open(sb.mapFile)
	if err != nil {
		return err
	}
	defer f.Close()

	addrs := make(map[string]bool)
	catchAll := make(map[string]bool)

	scanner := bufio.NewScanner(f)
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		// Format: "address OK" or "@domain OK"
		fields := strings.Fields(line)
		if len(fields) < 1 {
			continue
		}
		key := strings.ToLower(fields[0])
		if strings.HasPrefix(key, "@") {
			catchAll[key[1:]] = true
		} else {
			addrs[key] = true
		}
	}

	sb.mu.Lock()
	sb.addrs = addrs
	sb.catchAll = catchAll
	sb.mu.Unlock()

	return scanner.Err()
}

// Reload reloads the static map from disk (called on SIGHUP).
func (sb *staticBackend) Reload() error {
	return sb.load()
}

func (sb *staticBackend) Validate(_ context.Context, address string) (bool, error) {
	addr := strings.ToLower(address)
	sb.mu.RLock()
	defer sb.mu.RUnlock()

	if sb.addrs[addr] {
		return true, nil
	}

	parts := strings.SplitN(addr, "@", 2)
	if len(parts) == 2 && sb.catchAll[parts[1]] {
		return true, nil
	}

	return false, nil
}

// --- DB query backend ---

type dbBackend struct {
	db    *sql.DB
	query string
}

func (b *dbBackend) Validate(ctx context.Context, address string) (bool, error) {
	parts := strings.SplitN(address, "@", 2)
	if len(parts) != 2 {
		return false, nil
	}

	var result int
	err := b.db.QueryRowContext(ctx, b.query, parts[1], parts[0]).Scan(&result)
	if err == sql.ErrNoRows {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return true, nil
}

// --- API callback backend ---

type apiBackend struct {
	url    string
	secret string
	client *http.Client
}

func (b *apiBackend) Validate(ctx context.Context, address string) (bool, error) {
	body, err := json.Marshal(map[string]any{
		"op": "v1:recipient.validate",
		"args": map[string]string{
			"address":        address,
			"internalSecret": b.secret,
		},
	})
	if err != nil {
		return false, err
	}

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, b.url, bytes.NewReader(body))
	if err != nil {
		return false, err
	}
	req.Header.Set("Content-Type", "application/json")

	resp, err := b.client.Do(req)
	if err != nil {
		return false, fmt.Errorf("api callback: %w", err)
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		return false, fmt.Errorf("api callback: status %d", resp.StatusCode)
	}

	var envelope struct {
		State  string `json:"state"`
		Result struct {
			Exists bool `json:"exists"`
		} `json:"result"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&envelope); err != nil {
		return false, err
	}

	return envelope.Result.Exists, nil
}
