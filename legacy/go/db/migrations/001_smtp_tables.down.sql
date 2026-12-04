-- cloud-smtp: Drop all SMTP tables
DROP TABLE IF EXISTS feedback_events;
DROP TABLE IF EXISTS payment_gate_tokens;
DROP TABLE IF EXISTS composite_scores;
DROP TABLE IF EXISTS waf_blocklist;
DROP TABLE IF EXISTS dnsbl_cache;
DROP TABLE IF EXISTS rules;
DROP TABLE IF EXISTS ip_scores;
DROP TABLE IF EXISTS domain_scores;
DROP TABLE IF EXISTS sender_scores;
