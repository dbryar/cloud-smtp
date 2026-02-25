# cloud-smtp

A standalone, reputation-aware SMTP gateway with economic ingress control.

## Overview

cloud-smtp is an inbound SMTP server that evaluates sender reputation in real time and optionally challenges low-reputation senders with a payment gate. It is designed to be deployed as a standalone service in front of any mail store.

### Key Features

- **Reputation Engine** — Tracks sender, domain, IP, and composite scores with asymmetric dynamics (linear gain, convex loss)
- **Payment Gate** — Low-reputation senders receive an HTTP 402 challenge; payment permits a single message to transit the payment gate
- **Trust Scoring** — Weighted 5-signal scorer (IP, domain, authentication, sender history, user override)
- **Rule Engine** — Configurable rules with triggers (from_contains, domain_equals, score_below, etc.)
- **SMTP Filters** — DNSBL checking, IP rate limiting, SPF validation, greylisting
- **Pluggable Delivery** — Forwards accepted messages via HTTP to any backend (e.g. `v1:mail.ingest`)
- **Pluggable Recipients** — Static map, direct DB query, or API callback for recipient validation
- **Lazy Decay** — Scores decay toward neutral (50) with a 90-day half-life; bad actors don't decay upward

## Quick Start

```bash
# Build
go build ./cmd/cloud-smtp

# Run with config file
MAILLESS_SMTP_CONFIG=config/smtp.json ./cloud-smtp

# Run with environment variables
DATABASE_URL=postgres://... MAILLESS_DOMAIN=mx.example.com ./cloud-smtp
```

## Configuration

See `config/smtp.json` for a full example configuration. Key sections:

- `server` — Listen address, domain, TLS certificates
- `domains` — Accepted recipient domains
- `recipients` — Recipient validation backends (static, db, api)
- `delivery` — Where to forward accepted messages
- `database` — PostgreSQL connection for reputation/trust data
- `filters` — Rate limiting, DNSBL zones, greylisting
- `trust` — Weight configuration for trust scoring signals
- `gate` — Payment gate settings (threshold, reject floor, wallet address)

## Architecture

```
TCP connection
  → smtp.Server (EHLO/MAIL/RCPT/DATA/STARTTLS)
      → Filter.Check() at MAIL FROM [IP rate limiter]
      → RCPTFilter.CheckRCPT() at RCPT TO [reputation gate]
      → RecipientValidator.ValidateRecipient()
      → DATA collection
  → smtpd.InboundHandler
      → ParseEmail()
      → trust.Scorer.Calculate()
      → trust.RuleEngine.Evaluate()
      → DeliveryBackend.Deliver()
      → FeedbackProcessor.ProcessOutcome() [async]
```

## Documentation

- **[Concept](docs/concept.md)** — Economic ingress control: the problem, the design, and how it works
- **[Whitepaper](docs/whitepaper.md)** — Formal analysis comparing this approach to Hashcash, Goodmail, Bonded Sender, and all prior art
- **[IETF Internet-Draft](docs/draft-bryar-econfri-smtp-00.md)** — Proposed SMTP extension (ECONFRI) for reputation-gated economic challenges

## Database

cloud-smtp uses PostgreSQL for reputation and trust data. Run the migration:

```bash
psql $DATABASE_URL < db/migrations/001_smtp_tables.up.sql
```

Tables: `sender_scores`, `domain_scores`, `ip_scores`, `composite_scores`, `rules`, `dnsbl_cache`, `waf_blocklist`, `payment_gate_tokens`, `feedback_events`.

## License

Apache 2.0 — see [LICENSE](LICENSE).
