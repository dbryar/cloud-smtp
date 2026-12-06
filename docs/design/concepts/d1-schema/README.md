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
- ⏸️ Phase 9 ([release-recovery](../release-recovery/README.md)): `rep/0003` creates `settlements` (a write-ahead journal: written before `/settle`, then `settled` or `failed`) and `release_items` (one row per message per settlement: `releasing`, `stalled`, `refund_pending`, `review`, `delivered`, `refunding`, `refunded`). Existing `payment_receipts` rows are copied into `settlements` as `settled`, and the table is dropped.
- ✅ The trust scorer's allow/block override comes from `sender_lists` (DIR_DB), via `core::lists` (phase 3).
