-- Payment gate token queries

-- name: GetPaymentToken :one
SELECT * FROM payment_gate_tokens WHERE hash = $1;

-- name: GetPaymentTokenByFields :one
SELECT * FROM payment_gate_tokens
WHERE mta_domain = $1 AND mail_from = $2 AND rcpt_to = $3
AND status IN ('pending', 'paid')
ORDER BY created_at DESC
LIMIT 1;

-- name: CreatePaymentToken :one
INSERT INTO payment_gate_tokens (hash, mta_domain, mail_from, rcpt_to, cost_usd, wallet_addr, expires_at)
VALUES ($1, $2, $3, $4, $5, $6, $7)
RETURNING *;

-- name: UpdatePaymentTokenStatus :exec
UPDATE payment_gate_tokens
SET status = $2,
    paid_at = $3,
    consumed_at = $4,
    tx_hash = $5
WHERE hash = $1;

-- name: ConsumePaymentToken :execrows
UPDATE payment_gate_tokens
SET status = 'consumed', consumed_at = now()
WHERE hash = $1 AND status = 'paid';

-- name: ExpireOldTokens :exec
UPDATE payment_gate_tokens
SET status = 'expired'
WHERE status = 'pending' AND expires_at < now();

-- name: DeleteExpiredTokens :exec
DELETE FROM payment_gate_tokens
WHERE status = 'expired' AND expires_at < $1;

-- name: DeletePaymentToken :execrows
DELETE FROM payment_gate_tokens WHERE hash = $1;
