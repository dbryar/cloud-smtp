-- One sent message yields a `contacted` event per external recipient, all with the same
-- Message-ID and our user as `recipient`, so the sender joins the idempotency key. SQLite
-- can't change a UNIQUE constraint in place, so the table is rebuilt.
CREATE TABLE feedback_events_new (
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
    tenant           TEXT,
    UNIQUE (message_id, recipient, sender_address, outcome_type)
);
INSERT INTO feedback_events_new (id, message_id, outcome_type, sender_address, sender_domain,
    dkim_fingerprint, recipient, score_delta, source, created_at, tenant)
SELECT id, message_id, outcome_type, sender_address, sender_domain,
    dkim_fingerprint, recipient, score_delta, source, created_at, tenant
FROM feedback_events;
DROP TABLE feedback_events;
ALTER TABLE feedback_events_new RENAME TO feedback_events;

CREATE INDEX feedback_events_sender_idx ON feedback_events (sender_address, created_at);
CREATE INDEX feedback_events_domain_idx ON feedback_events (sender_domain, created_at);
CREATE INDEX feedback_events_recipient_idx ON feedback_events (recipient);
CREATE INDEX feedback_events_created_idx ON feedback_events (created_at);
-- Only positive, tenant-attributed rows feed the per-tenant gain cap.
CREATE INDEX feedback_events_tenant_idx ON feedback_events (tenant, sender_domain, created_at)
    WHERE tenant IS NOT NULL AND score_delta > 0;

-- Prune and forget by recipient, correspondent and age.
CREATE INDEX correspondents_correspondent_idx ON correspondents (correspondent);
CREATE INDEX correspondents_last_idx ON correspondents (last_at);

-- A recipient the store has erased or given to someone else, and when (the `forgotten`
-- event's time). Events about it from before then are ignored, so a late retry can't give
-- the address's next holder the previous holder's correspondents. One row per address.
CREATE TABLE forgotten_recipients (
    recipient TEXT PRIMARY KEY,
    at        INTEGER NOT NULL
);
