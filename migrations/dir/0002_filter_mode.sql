-- Per-domain filter mode and catch-all.
--   filter_mode: 'shadow' delivers everything and records the verdict it would have
--                given (X-Edge-Mail-* headers, logs, reputation); 'enforce' acts on it.
--                New domains start in shadow mode.
--   catch_all:   1 = every local part exists, so `addresses` needn't list them.
ALTER TABLE domains ADD COLUMN filter_mode TEXT NOT NULL DEFAULT 'shadow'
    CHECK (filter_mode IN ('shadow', 'enforce'));
ALTER TABLE domains ADD COLUMN catch_all INTEGER NOT NULL DEFAULT 0
    CHECK (catch_all IN (0, 1));
