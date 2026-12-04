-- REP_DB: reputation, rules and feedback for the edge-mail gateway.
-- Ported from legacy/go/db/migrations/001_smtp_tables.up.sql (Postgres) to D1/SQLite:
--   TIMESTAMPTZ -> INTEGER unix seconds, BOOLEAN -> INTEGER 0/1, JSONB -> TEXT (JSON),
--   UUID -> TEXT, INET -> TEXT, money -> INTEGER micro-USD.
-- Dropped: dnsbl_cache, waf_blocklist (now KV), payment_gate_tokens (now the Token Durable Object).

CREATE TABLE sender_scores (
    email_address TEXT PRIMARY KEY,
    domain        TEXT NOT NULL,
    score         REAL NOT NULL DEFAULT 50,
    message_count INTEGER NOT NULL DEFAULT 0,
    spam_count    INTEGER NOT NULL DEFAULT 0,
    last_seen     INTEGER,
    user_blocked  INTEGER NOT NULL DEFAULT 0 CHECK (user_blocked IN (0, 1)),
    user_allowed  INTEGER NOT NULL DEFAULT 0 CHECK (user_allowed IN (0, 1)),
    created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at    INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX sender_scores_domain_idx ON sender_scores (domain);

CREATE TABLE domain_scores (
    domain        TEXT PRIMARY KEY,
    score         REAL NOT NULL DEFAULT 50,
    dmarc_policy  TEXT,
    spf_valid     INTEGER CHECK (spf_valid IN (0, 1)),
    dkim_valid    INTEGER CHECK (dkim_valid IN (0, 1)),
    first_seen    INTEGER NOT NULL DEFAULT (unixepoch()),
    last_seen     INTEGER,
    message_count INTEGER NOT NULL DEFAULT 0,
    spam_count    INTEGER NOT NULL DEFAULT 0,
    updated_at    INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE ip_scores (
    ip_address       TEXT PRIMARY KEY,
    score            REAL NOT NULL DEFAULT 50,
    is_blacklisted   INTEGER NOT NULL DEFAULT 0 CHECK (is_blacklisted IN (0, 1)),
    blacklist_reason TEXT,
    blacklisted_at   INTEGER,
    last_seen        INTEGER,
    connection_count INTEGER NOT NULL DEFAULT 0,
    reject_count     INTEGER NOT NULL DEFAULT 0,
    updated_at       INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX ip_scores_blacklisted_idx ON ip_scores (is_blacklisted) WHERE is_blacklisted = 1;

-- MTA org domain + sender domain reputation (ECONFRI composite identity).
CREATE TABLE composite_scores (
    mta_domain    TEXT NOT NULL,
    sender_domain TEXT NOT NULL,
    score         REAL NOT NULL DEFAULT 50,
    last_seen     INTEGER NOT NULL DEFAULT (unixepoch()),
    message_count INTEGER NOT NULL DEFAULT 0,
    spam_count    INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at    INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (mta_domain, sender_domain)
);
CREATE INDEX composite_scores_sender_idx ON composite_scores (sender_domain);

-- Filter rules. header_contains is now evaluated (Go parsed but ignored it);
-- it lives inside trigger_json alongside the other trigger fields.
CREATE TABLE rules (
    id            TEXT PRIMARY KEY,
    recipient     TEXT,                       -- NULL = applies to every recipient
    type          TEXT NOT NULL CHECK (type IN ('spam', 'allow', 'custom')),
    name          TEXT,
    trigger_json  TEXT NOT NULL CHECK (json_valid(trigger_json)),
    action        TEXT NOT NULL CHECK (action IN ('block', 'quarantine', 'tag', 'allow', 'flag')),
    action_params TEXT CHECK (action_params IS NULL OR json_valid(action_params)),
    priority      INTEGER NOT NULL DEFAULT 0,
    enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    hit_count     INTEGER NOT NULL DEFAULT 0,
    last_hit      INTEGER,
    created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at    INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX rules_recipient_idx ON rules (recipient) WHERE enabled = 1;

-- Reputation feedback after evaluation (filter outcomes and client events).
-- message_id is the RFC 5322 Message-ID; recipient replaces the old numeric mailbox_id.
CREATE TABLE feedback_events (
    id               INTEGER PRIMARY KEY,
    message_id       TEXT NOT NULL,
    outcome_type     TEXT NOT NULL,
    sender_address   TEXT NOT NULL,
    sender_domain    TEXT NOT NULL,
    dkim_fingerprint TEXT,
    recipient        TEXT NOT NULL,
    score_delta      REAL NOT NULL,
    source           TEXT NOT NULL DEFAULT 'pipeline',
    created_at       INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE (message_id, recipient, outcome_type)
);
CREATE INDEX feedback_events_sender_idx ON feedback_events (sender_address, created_at);
CREATE INDEX feedback_events_domain_idx ON feedback_events (sender_domain, created_at);

-- Audit of settled payments. Live token state is in the Token Durable Object;
-- this table is the queryable record once a token is paid.
CREATE TABLE payment_receipts (
    token_hash  TEXT PRIMARY KEY,
    mta_domain  TEXT NOT NULL,
    mail_from   TEXT NOT NULL,
    rcpt_to     TEXT NOT NULL,
    price_musd  INTEGER NOT NULL,             -- micro-USD
    adapter     TEXT NOT NULL,                -- e.g. 'x402-base-usdc', 'mock'
    tx_ref      TEXT,
    paid_at     INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX payment_receipts_sender_idx ON payment_receipts (mail_from, paid_at);
