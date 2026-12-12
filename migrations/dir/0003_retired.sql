-- Retired local parts: an address the mail store retired after its holder was erased.
-- Mail to it is refused at SMTP, even on a domain with a catch-all collector, so an erased
-- person's mail never reaches whoever collects unknown addresses. The store writes rows
-- here (an admin write) when it retires an address and deletes them if it is reissued.
CREATE TABLE retired (
    domain     TEXT NOT NULL REFERENCES domains (name) ON DELETE CASCADE,
    local_part TEXT NOT NULL,
    retired_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (domain, local_part)
);
