-- Established correspondence (draft section 4.6): a recipient that has written to or
-- replied to a sender is never sent a challenge for that sender's mail. Written from the
-- `contacted` and `replied` feedback outcomes the mail store sends.
CREATE TABLE correspondents (
    recipient     TEXT NOT NULL,
    correspondent TEXT NOT NULL,
    last_at       INTEGER NOT NULL,
    PRIMARY KEY (recipient, correspondent)
);

-- The mail store's tenant for the recipient, so positive reports can be capped per
-- tenant and sender domain.
ALTER TABLE feedback_events ADD COLUMN tenant TEXT;
CREATE INDEX feedback_events_tenant_idx ON feedback_events (tenant, sender_domain, created_at)
    WHERE tenant IS NOT NULL;
