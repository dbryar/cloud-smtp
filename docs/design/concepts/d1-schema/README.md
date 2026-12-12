# d1-schema

**Level**: 🔧 Plumbing · **Complexity**: 🟨 Moderate · **Status**: 🟠 Evolving (Round 1) · **Phase**: 0
**Last Updated**: 2026-12-04

## TL;DR

There are two D1 databases. `REP_DB` ports the reputation tables from `legacy/go/db/migrations/001_smtp_tables.up.sql` (removed; in git at `52a8260`), translated to SQLite. `DIR_DB` is new and holds the recipient directory. Storage tables (objects, refs, tags, mail records) belong to the storage project.

## Design

### Type mapping (Postgres → SQLite/D1)

| Postgres | D1 |
|---|---|
| `NUMERIC`, `DOUBLE PRECISION` scores | `REAL` (0–100 scores) |
| money | `INTEGER` micro-USD (see [gate-economics](../gate-economics/README.md)) |
| `TIMESTAMPTZ` | `INTEGER` unix seconds |
| `JSONB` | `TEXT` holding JSON (`json_extract` for reads) |
| `UUID` / `BIGSERIAL` | `TEXT` / `INTEGER PRIMARY KEY` |

### REP_DB (`migrations/rep/0001_init.sql`)

| Table | Source | Change |
|---|---|---|
| `sender_scores`, `domain_scores`, `ip_scores`, `composite_scores` | 001_smtp_tables | Types only |
| `rules` | 001_smtp_tables | Adds a `header_contains` column, which is now evaluated |
| `feedback_events` | 001_smtp_tables | Types only |
| `payment_gate_tokens` | 001_smtp_tables | **Dropped**: token state lives in the `Token` DO. An audit row for paid tokens may come back in Round 2 |
| `dnsbl_cache`, `waf_blocklist` | 001_smtp_tables | **Dropped**: they move to KV `CACHE` / `CONFIG` |

### DIR_DB (`migrations/dir/0001_init.sql`, `0002_filter_mode.sql`)

`domains(name PK, delivery_mode, delivery_target, filter_mode shadow|enforce, catch_all)`, `addresses(domain, local_part, PK both)`, `aliases(domain, local_part, target)`, `sender_lists(owner, pattern, kind allow|block)`.

`delivery_mode` and `delivery_target` let each domain choose forward or API (see [delivery](../delivery/README.md)).

## Open Questions
- ✅ Audit table for paid tokens: `payment_receipts`. Rebuilt in `rep/0002` keyed by settlement transaction (phase 5).
- ⏸️ Phase 9 ([release-recovery](../release-recovery/README.md), settled in Round 8): a separate D1 database **`PAY_DB`** (R6-01) with `settlements` (write-ahead journal: `pending`, `settled`, `finishing`, `released`, `failed`; replaces `payment_receipts`, whose rows are copied in) and `release_items` (one row per message per settlement: `releasing`, `sending` with a lease, `stalled`, `refund_pending`, `review`, `refunding`, `delivered`, `refunded`), with partial indexes on the open states. The full column lists are in release-recovery.
- ✅ The trust scorer's allow/block override comes from `sender_lists` (DIR_DB), via `core::lists` (phase 3).

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-01 (Critical).** `feedback_events` is pruned after 35 days by the weekly cron, in batches; complaint pairs move to `complaints(sender_address, recipient, created_at)` kept 1 year. **Built in v0.3.0, simplified:** the weekly cron deletes `feedback_events` rows older than 35 days except complaints (`user_spam`, `user_blocked`), which stay a year in the same table, so no `complaints` table. `correspondents` rows older than 548 days are deleted too. Migration 0004 adds the sender to the idempotency key and indexes for pruning and forgetting. Payment data moves to its own database, `PAY_DB` (receipts now, the phase 9 journal and release items later), so a full reputation database can never block money.
- **R6-14.** `settlements`, `release_items` and refunds record `network`, `asset` and `pay_to`.
- **R6-16.** Index for the complaint lookup (on the new table).
- **R6-21.** `release_items` gets a partial index on open states and finished rows are archived.

