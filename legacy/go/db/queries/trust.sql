-- Trust queries for trust-engine service

-- name: GetSenderScore :one
SELECT * FROM sender_scores WHERE email_address = $1;

-- name: UpsertSenderScore :one
INSERT INTO sender_scores (email_address, domain, score, message_count, last_seen)
VALUES ($1, $2, $3, 1, now())
ON CONFLICT (email_address) DO UPDATE SET
    score = $3,
    message_count = sender_scores.message_count + 1,
    last_seen = now(),
    updated_at = now()
RETURNING *;

-- name: UpdateSenderBlocked :exec
UPDATE sender_scores SET user_blocked = $2, updated_at = now()
WHERE email_address = $1;

-- name: UpdateSenderAllowed :exec
UPDATE sender_scores SET user_allowed = $2, updated_at = now()
WHERE email_address = $1;

-- name: GetDomainScore :one
SELECT * FROM domain_scores WHERE domain = $1;

-- name: UpsertDomainScore :one
INSERT INTO domain_scores (domain, score, dmarc_policy, spf_valid, dkim_valid, last_seen, message_count)
VALUES ($1, $2, $3, $4, $5, now(), 1)
ON CONFLICT (domain) DO UPDATE SET
    score = $2,
    dmarc_policy = COALESCE($3, domain_scores.dmarc_policy),
    spf_valid = COALESCE($4, domain_scores.spf_valid),
    dkim_valid = COALESCE($5, domain_scores.dkim_valid),
    message_count = domain_scores.message_count + 1,
    last_seen = now(),
    updated_at = now()
RETURNING *;

-- name: GetIPScore :one
SELECT * FROM ip_scores WHERE ip_address = $1;

-- name: UpsertIPScore :one
INSERT INTO ip_scores (ip_address, score, connection_count, last_seen)
VALUES ($1, $2, 1, now())
ON CONFLICT (ip_address) DO UPDATE SET
    score = $2,
    connection_count = ip_scores.connection_count + 1,
    last_seen = now(),
    updated_at = now()
RETURNING *;

-- name: IncrementIPRejectCount :exec
UPDATE ip_scores SET reject_count = reject_count + 1, updated_at = now()
WHERE ip_address = $1;

-- name: BlacklistIP :exec
UPDATE ip_scores
SET is_blacklisted = true, blacklist_reason = $2, blacklisted_at = now(), updated_at = now()
WHERE ip_address = $1;

-- name: GetDNSBLCache :one
SELECT * FROM dnsbl_cache
WHERE ip_address = $1 AND list_name = $2 AND expires_at > now();

-- name: UpsertDNSBLCache :exec
INSERT INTO dnsbl_cache (ip_address, list_name, is_listed, expires_at)
VALUES ($1, $2, $3, $4)
ON CONFLICT (ip_address, list_name) DO UPDATE SET
    is_listed = $3,
    checked_at = now(),
    expires_at = $4;

-- name: IsWAFBlocked :one
SELECT EXISTS(
    SELECT 1 FROM waf_blocklist
    WHERE ip_address = $1
    AND (expires_at IS NULL OR expires_at > now())
);

-- name: AddWAFBlock :exec
INSERT INTO waf_blocklist (ip_address, reason, expires_at)
VALUES ($1, $2, $3)
ON CONFLICT (ip_address) DO UPDATE SET
    reason = $2,
    expires_at = $3,
    added_at = now(),
    synced_to_waf = false;

-- name: ListEnabledRules :many
SELECT * FROM rules
WHERE enabled = true
AND (mailbox_id IS NULL OR mailbox_id = $1)
ORDER BY priority DESC;

-- name: CreateRule :one
INSERT INTO rules (mailbox_id, type, name, trigger_json, action, action_params, priority, created_by, created_by_agent)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
RETURNING *;

-- name: IncrementRuleHitCount :exec
UPDATE rules SET hit_count = hit_count + 1, last_hit = now(), updated_at = now()
WHERE id = $1;

-- name: ListRulesByMailbox :many
SELECT * FROM rules
WHERE mailbox_id = $1
ORDER BY priority DESC;

-- name: DecayInactiveSenderScores :exec
UPDATE sender_scores
SET score = GREATEST(10, score * 0.95), updated_at = now()
WHERE last_seen < now() - interval '30 days'
AND score > 10;
