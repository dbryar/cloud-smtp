-- cloud-smtp: SMTP-relevant tables
-- Extracted from mail-less migrations 001 + 002

-- =============================================================================
-- TRUST TABLES (from 001_initial)
-- =============================================================================

CREATE TABLE sender_scores (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email_address TEXT NOT NULL,
    domain TEXT NOT NULL,
    score REAL NOT NULL DEFAULT 50,
    message_count INTEGER NOT NULL DEFAULT 0,
    spam_count INTEGER NOT NULL DEFAULT 0,
    last_seen TIMESTAMPTZ,
    user_blocked BOOLEAN NOT NULL DEFAULT false,
    user_allowed BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX sender_scores_email_idx ON sender_scores (email_address);
CREATE INDEX sender_scores_domain_idx ON sender_scores (domain);

CREATE TABLE domain_scores (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    domain TEXT NOT NULL,
    score REAL NOT NULL DEFAULT 50,
    dmarc_policy TEXT,
    spf_valid BOOLEAN,
    dkim_valid BOOLEAN,
    first_seen TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen TIMESTAMPTZ,
    message_count INTEGER NOT NULL DEFAULT 0,
    spam_count INTEGER NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX domain_scores_domain_idx ON domain_scores (domain);

CREATE TABLE ip_scores (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    ip_address INET NOT NULL,
    score REAL NOT NULL DEFAULT 50,
    is_blacklisted BOOLEAN NOT NULL DEFAULT false,
    blacklist_reason TEXT,
    blacklisted_at TIMESTAMPTZ,
    last_seen TIMESTAMPTZ,
    connection_count INTEGER NOT NULL DEFAULT 0,
    reject_count INTEGER NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX ip_scores_address_idx ON ip_scores (ip_address);
CREATE INDEX ip_scores_blacklisted_idx ON ip_scores (is_blacklisted) WHERE is_blacklisted = true;

CREATE TABLE rules (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    mailbox_id UUID,
    type TEXT NOT NULL,
    name TEXT,
    trigger_json JSONB NOT NULL,
    action TEXT NOT NULL,
    action_params JSONB,
    priority INTEGER NOT NULL DEFAULT 0,
    enabled BOOLEAN NOT NULL DEFAULT true,
    created_by UUID,
    created_by_agent BOOLEAN NOT NULL DEFAULT false,
    hit_count INTEGER NOT NULL DEFAULT 0,
    last_hit TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT type_check CHECK (type IN ('spam', 'allow', 'custom')),
    CONSTRAINT action_check CHECK (action IN ('block', 'quarantine', 'tag', 'allow', 'flag'))
);

CREATE INDEX rules_mailbox_idx ON rules (mailbox_id);
CREATE INDEX rules_enabled_idx ON rules (enabled) WHERE enabled = true;

CREATE TABLE dnsbl_cache (
    ip_address INET NOT NULL,
    list_name TEXT NOT NULL,
    is_listed BOOLEAN NOT NULL,
    checked_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (ip_address, list_name)
);

CREATE INDEX dnsbl_cache_expires_idx ON dnsbl_cache (expires_at);

CREATE TABLE waf_blocklist (
    ip_address INET PRIMARY KEY,
    reason TEXT NOT NULL,
    added_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ,
    synced_to_waf BOOLEAN NOT NULL DEFAULT false
);

-- =============================================================================
-- ECONOMIC INGRESS TABLES (from 002_economic_ingress)
-- =============================================================================

-- Composite scores: MTA org domain + sender domain reputation tracking
CREATE TABLE composite_scores (
    mta_domain    TEXT NOT NULL,
    sender_domain TEXT NOT NULL,
    score         REAL NOT NULL DEFAULT 50,
    last_seen     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    message_count INTEGER NOT NULL DEFAULT 0,
    spam_count    INTEGER NOT NULL DEFAULT 0,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (mta_domain, sender_domain)
);

CREATE INDEX idx_composite_scores_mta ON composite_scores (mta_domain);
CREATE INDEX idx_composite_scores_sender ON composite_scores (sender_domain);

-- Payment gate tokens: token lifecycle for payment challenges
CREATE TABLE payment_gate_tokens (
    hash          TEXT PRIMARY KEY,
    mta_domain    TEXT NOT NULL,
    mail_from     TEXT NOT NULL,
    rcpt_to       TEXT NOT NULL,
    cost_usd      NUMERIC(12, 2) NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending',
    wallet_addr   TEXT NOT NULL DEFAULT '',
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    paid_at       TIMESTAMPTZ,
    consumed_at   TIMESTAMPTZ,
    tx_hash       TEXT,
    expires_at    TIMESTAMPTZ NOT NULL,
    CONSTRAINT valid_token_status CHECK (status IN ('pending', 'paid', 'consumed', 'expired'))
);

CREATE INDEX idx_pgt_status ON payment_gate_tokens (status) WHERE status = 'paid';
CREATE INDEX idx_pgt_expires ON payment_gate_tokens (expires_at) WHERE status = 'pending';
CREATE INDEX idx_pgt_mta_from_to ON payment_gate_tokens (mta_domain, mail_from, rcpt_to);

-- Feedback events: reputation feedback after message evaluation
CREATE TABLE feedback_events (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    message_id      BIGINT NOT NULL,
    outcome_type    TEXT NOT NULL,
    sender_address  TEXT NOT NULL,
    sender_domain   TEXT NOT NULL,
    dkim_fingerprint TEXT,
    mailbox_id      BIGINT NOT NULL,
    score_delta     DOUBLE PRECISION NOT NULL,
    source          TEXT NOT NULL DEFAULT 'pipeline',
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (message_id, outcome_type)
);

CREATE INDEX idx_feedback_events_sender ON feedback_events (sender_address, created_at);
CREATE INDEX idx_feedback_events_domain ON feedback_events (sender_domain, created_at);
