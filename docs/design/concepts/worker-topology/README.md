# worker-topology

**Level**: 🛣️ Highway · **Complexity**: 🟨 Moderate · **Status**: 🟠 Evolving (Round 1) · **Phase**: 0
**Last Updated**: 2026-12-04

## TL;DR

There are two Workers, `filter` (email handler) and `pay` (fetch handler, owns the `Token` Durable Object), sharing the `core` crate. Every binding has a distinct, upper-case, purpose-named identifier, following Cloudflare's convention. One binding name per resource, never reused across D1, R2, KV or Queues.

## Problem

The source doc named both a D1 database and an R2 bucket `MAIL` inside the same Worker. That is impossible, because bindings share one `env` namespace. With storage split out, the gateway's resources also shrink.

## Design

### Resources

| Resource | Type | Binding | Holds |
|---|---|---|---|
| `edge-mail-rep` | D1 | `REP_DB` | scores, rules, feedback events |
| `edge-mail-dir` | D1 | `DIR_DB` | domains, addresses, aliases, allow/block lists |
| `edge-mail-messages` | R2 | `MESSAGES` | `held/` (gated mail) and `stage/` (accepted mail awaiting API delivery); lifecycle rules per prefix |
| `edge-mail-config` | KV | `CONFIG` | `config:v1` (trust weights, gate settings, DNSBL zones), block list |
| `edge-mail-cache` | KV | `CACHE` | DNSBL results (1 h), hot score cache |
| `edge-mail-deliver` | Queue | `DELIVER_QUEUE` | accepted mail for API delivery (only if [delivery](../delivery/README.md) picks the API mode) |
| `edge-mail-feedback` | Queue | `FEEDBACK_QUEUE` | outcomes and client events |
| `Token` | Durable Object class in `pay` | `TOKEN` | per-token state, atomic pay-and-consume |
| rate limiters | Rate Limiting | `IP_LIMITER`, `SENDER_LIMITER` | 100 per 60 s per IP (as today); per-sender limit TBD |
| ~~send_email~~ | ~~Email binding~~ | ~~`CHALLENGE_MAIL`~~ | Removed 2026-12-06: the filter never sends payment requests by email ([challenge-flow abuse](../challenge-flow/abuse.md)) |

### Bindings per Worker

| Worker | D1 | R2 | KV | Queues | Other |
|---|---|---|---|---|---|
| filter | `REP_DB`, `DIR_DB` | `MESSAGES` | `CONFIG`, `CACHE` | produce `DELIVER_QUEUE`, `FEEDBACK_QUEUE` | `TOKEN` (script_name = pay), `IP_LIMITER`, `SENDER_LIMITER`, Cron (compaction, expiry) |
| pay | `REP_DB` | `MESSAGES` | `CONFIG` | produce `DELIVER_QUEUE` | defines `TOKEN` + migration tag `v1` |

### Payment host (Round 3, owner)

There is one canonical host, `payments.nexustech.com.au`, a Workers Custom Domain on `pay`. Every mail domain on Cloudflare also gets a `pay.<domain>` alias:
- a **proxied CNAME** `pay.<domain>` → `payments.nexustech.com.au`, and
- a **zone route** `pay.<domain>/*` → `edge-mail-pay` in `crates/pay/wrangler.toml`.

The route runs the Worker before any origin, so the CNAME target only needs to exist for DNS. The filter builds each 402 link from `PAY_LINK_TEMPLATE = "https://pay.{domain}"`, using the recipient's domain, so a sender sees a link on the domain they wrote to. workers.dev is off for `pay`.

**Onboarding a mail domain** therefore adds two things besides Email Routing: the `pay` CNAME (API token) and a route line in `pay`'s `wrangler.toml`. Domains whose DNS isn't on Cloudflare (e.g. bryar.com.au) can't have an alias, and would need a fallback link to `payments.nexustech.com.au`.

Vars: `PAY_LINK_TEMPLATE`, `WALLET_ADDR`. Spike-only secret: `FORWARD_TEST_TO`. Secrets: `SPAMHAUS_DQS_KEY`, payment adapter keys, `DELIVERY_API_TOKEN` (API mode).

The `FEEDBACK_QUEUE` consumer is open. It could be in filter (one Worker consumes its own queue), or the storage project could produce events into it. Phase 0 declares the producer only.

## Key Decisions
- ✅ Binding names are unique per Worker and say their type or purpose (owner: "use the Cloudflare design")
- ✅ `Token` DO class lives in pay; filter references it with `script_name` (owner OK)
- ⏸️ `DELIVER_QUEUE` and `MESSAGES/stage/` exist only if delivery uses the API mode. Phase 0 declares them anyway, because removing them later is cheap.

## Relationships
- Depends on: [challenge-flow](../challenge-flow/README.md), [delivery](../delivery/README.md)
- Used by: [repo-scaffold](../repo-scaffold/README.md), [d1-schema](../d1-schema/README.md)
