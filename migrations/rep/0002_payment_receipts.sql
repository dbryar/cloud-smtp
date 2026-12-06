-- One row per settled payment. A token names a (MTA domain, sender, recipient) tuple and
-- can be paid more than once over time (each payment releases the messages waiting then),
-- so the key is the settlement transaction, not the token. The 0001 table was never written.
DROP TABLE IF EXISTS payment_receipts;
CREATE TABLE payment_receipts (
    id          INTEGER PRIMARY KEY,
    token_hash  TEXT NOT NULL,
    mta_domain  TEXT NOT NULL,
    mail_from   TEXT NOT NULL,
    rcpt_to     TEXT NOT NULL,
    price_musd  INTEGER NOT NULL,             -- micro-USD = USDC atomic units
    messages    INTEGER NOT NULL,             -- held messages this payment released
    adapter     TEXT NOT NULL,                -- e.g. 'x402-exact'
    network     TEXT NOT NULL,                -- CAIP-2, e.g. 'eip155:84532'
    payer       TEXT NOT NULL,
    tx_ref      TEXT NOT NULL UNIQUE,
    paid_at     INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX payment_receipts_sender_idx ON payment_receipts (mail_from, paid_at);
CREATE INDEX payment_receipts_token_idx ON payment_receipts (token_hash);
