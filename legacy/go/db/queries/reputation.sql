-- Reputation queries for economic-reputation-engine

-- name: GetCompositeScore :one
SELECT * FROM composite_scores
WHERE mta_domain = $1 AND sender_domain = $2;

-- name: UpsertCompositeScore :one
INSERT INTO composite_scores (mta_domain, sender_domain, score, last_seen, message_count)
VALUES ($1, $2, $3, now(), 1)
ON CONFLICT (mta_domain, sender_domain) DO UPDATE SET
    score = $3,
    message_count = composite_scores.message_count + 1,
    last_seen = now(),
    updated_at = now()
RETURNING *;

-- name: IncrementCompositeSpamCount :exec
UPDATE composite_scores SET spam_count = spam_count + 1, updated_at = now()
WHERE mta_domain = $1 AND sender_domain = $2;

-- name: DeleteCompositeScore :exec
DELETE FROM composite_scores
WHERE mta_domain = $1 AND sender_domain = $2;

-- name: ListStaleCompositeScores :many
SELECT * FROM composite_scores
WHERE last_seen < $1
ORDER BY last_seen ASC
LIMIT $2;

-- name: ListStaleSenderScores :many
SELECT * FROM sender_scores
WHERE last_seen < $1
ORDER BY last_seen ASC
LIMIT $2;

-- name: ListStaleDomainScores :many
SELECT * FROM domain_scores
WHERE last_seen < $1
ORDER BY last_seen ASC
LIMIT $2;

-- name: ListStaleIPScores :many
SELECT * FROM ip_scores
WHERE last_seen < $1
ORDER BY last_seen ASC
LIMIT $2;

-- name: DeleteSenderScore :exec
DELETE FROM sender_scores WHERE email_address = $1;

-- name: DeleteDomainScore :exec
DELETE FROM domain_scores WHERE domain = $1;

-- name: DeleteIPScore :exec
DELETE FROM ip_scores WHERE ip_address = $1;

-- name: UpdateSenderScoreValue :exec
UPDATE sender_scores SET score = $2, last_seen = now(), updated_at = now()
WHERE email_address = $1;

-- name: UpdateDomainScoreValue :exec
UPDATE domain_scores SET score = $2, last_seen = now(), updated_at = now()
WHERE domain = $1;

-- name: UpdateCompositeScoreValue :exec
UPDATE composite_scores SET score = $2, last_seen = now(), updated_at = now()
WHERE mta_domain = $1 AND sender_domain = $2;
