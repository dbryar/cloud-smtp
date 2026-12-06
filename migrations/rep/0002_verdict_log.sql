-- One row per message the filter decided on, in shadow and enforce mode, for labelling
-- during validation (proposal-validation H1, H2, H9). `label` is set by the operator.
-- Holds subjects and addresses: operator data, never exported to the repo.
CREATE TABLE verdict_log (
    id            INTEGER PRIMARY KEY,
    message_id    TEXT NOT NULL,
    recipient     TEXT NOT NULL,
    mode          TEXT NOT NULL CHECK (mode IN ('shadow', 'enforce')),
    sender        TEXT NOT NULL,
    header_from   TEXT,
    subject       TEXT,
    remote_ip     TEXT,
    spf           TEXT,
    dkim          TEXT,
    dmarc         TEXT,
    verdict       TEXT NOT NULL,
    score         REAL,
    detail        TEXT NOT NULL,
    label         TEXT CHECK (label IN ('wanted', 'unwanted')),
    labelled_at   INTEGER,
    created_at    INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE (message_id, recipient)
);
CREATE INDEX verdict_log_created_idx ON verdict_log (created_at);
