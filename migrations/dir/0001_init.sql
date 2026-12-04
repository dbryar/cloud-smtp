-- DIR_DB: the recipient directory for the edge-mail gateway.
-- One row per hosted domain; delivery is chosen per domain (forward as MTA, or API).

CREATE TABLE domains (
    name            TEXT PRIMARY KEY,
    delivery_mode   TEXT NOT NULL CHECK (delivery_mode IN ('forward', 'api')),
    -- forward: the verified destination address template, e.g. '{local}@legacy.example.com'
    -- api:     the API target name, e.g. 'storage' (service binding) or an https URL
    delivery_target TEXT NOT NULL,
    enabled         INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE addresses (
    domain     TEXT NOT NULL REFERENCES domains (name) ON DELETE CASCADE,
    local_part TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (domain, local_part)
);

CREATE TABLE aliases (
    domain     TEXT NOT NULL REFERENCES domains (name) ON DELETE CASCADE,
    local_part TEXT NOT NULL,
    target     TEXT NOT NULL,                 -- full address it resolves to
    PRIMARY KEY (domain, local_part)
);

-- Per-recipient allow and block lists. owner '*' = every recipient.
CREATE TABLE sender_lists (
    owner      TEXT NOT NULL,
    pattern    TEXT NOT NULL,                 -- address, @domain, or *@domain
    kind       TEXT NOT NULL CHECK (kind IN ('allow', 'block')),
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (owner, pattern)
);
