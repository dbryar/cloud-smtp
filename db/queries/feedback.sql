-- Feedback event queries for post-data-feedback

-- name: InsertFeedbackEvent :one
INSERT INTO feedback_events (message_id, outcome_type, sender_address, sender_domain, dkim_fingerprint, mailbox_id, score_delta, source)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
ON CONFLICT (message_id, outcome_type) DO NOTHING
RETURNING *;

-- name: GetFeedbackByMessage :many
SELECT * FROM feedback_events WHERE message_id = $1;

-- name: GetFeedbackBySender :many
SELECT * FROM feedback_events
WHERE sender_address = $1
ORDER BY created_at DESC
LIMIT $2;
