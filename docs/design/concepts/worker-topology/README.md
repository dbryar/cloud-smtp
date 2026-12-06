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
| `edge-mail-release` | Queue | `RELEASE_QUEUE` | paid messages to release; consumed by pay (built in phase 5) |
| `edge-mail-release-dlq` | Queue | (dead-letter queue of `edge-mail-release`) | releases that used up their retries; consumed by pay. **Planned, phase 9** ([release-recovery](../release-recovery/README.md)) |
| send_email | Email binding | `RELEASE_MAIL` | re-sends released copies to verified destinations (phase 5) |
| send_email | Email binding | `ALERT_MAIL` | operator alerts, restricted to `ALERT_TO`. **Planned, phase 9** |
| rate limiters | Rate Limiting | `IP_LIMITER`, `SENDER_LIMITER` | 100 per 60 s per IP (as today); per-sender limit TBD |
| ~~send_email~~ | ~~Email binding~~ | ~~`CHALLENGE_MAIL`~~ | Removed 2026-12-06: the filter never sends payment requests by email ([challenge-flow abuse](../challenge-flow/abuse.md)) |

### Bindings per Worker

| Worker | D1 | R2 | KV | Queues | Other |
|---|---|---|---|---|---|
| filter | `REP_DB`, `DIR_DB` | `MESSAGES` | `CONFIG`, `CACHE` | produce `DELIVER_QUEUE`, `FEEDBACK_QUEUE` | `TOKEN` (script_name = pay), `IP_LIMITER`, `SENDER_LIMITER`, Cron (compaction, expiry) |
| pay | `REP_DB` | `MESSAGES` | `CONFIG` (also `pay-config:v1`, phase 9) | produce `DELIVER_QUEUE`, `RELEASE_QUEUE`; consume `edge-mail-release` (and its DLQ, phase 9) | defines `TOKEN` + migration tag `v1`; `RELEASE_MAIL`; phase 9: Cron `*/15 * * * *` (reconciler), `ALERT_MAIL` |

### Payment host (Round 3, owner)

There is one canonical host, `payments.nexustech.com.au`, a Workers Custom Domain on `pay`. Every mail domain on Cloudflare also gets a `pay.<domain>` alias:
- a **proxied CNAME** `pay.<domain>` → `payments.nexustech.com.au`, and
- a **zone route** `pay.<domain>/*` → `edge-mail-pay`, generated from `PAY_ALIAS_DOMAINS` into the pay Worker's config (see [DEPLOY.md](../../../../DEPLOY.md)).

The route runs the Worker before any origin, so the CNAME target only needs to exist for DNS. The filter builds each 402 link from `PAY_LINK_TEMPLATE = "https://pay.{domain}"`, using the recipient's domain, so a sender sees a link on the domain they wrote to. workers.dev is off for `pay`.

**Onboarding a mail domain** therefore adds two things besides Email Routing: the `pay` CNAME (API token) and a route line in `pay`'s `wrangler.toml`. Domains whose DNS isn't on Cloudflare (e.g. bryar.com.au) can't have an alias, and would need a fallback link to `payments.nexustech.com.au`.

Vars: `PAY_LINK_TEMPLATE`, `WALLET_ADDR`, `X402_*`, `FACILITATOR_URL` (ordered list). Phase 9: `ALERT_TO` (a verified destination, default `postmaster@<domain>`, set outside the repo) and the secret `REFUND_WALLET_KEY` (the refund float wallet; the receiving wallet's key never reaches a Worker). Spike-only secret: `FORWARD_TEST_TO`. Secrets: `SPAMHAUS_DQS_KEY`, payment adapter keys, `DELIVERY_API_TOKEN` (API mode).

The `FEEDBACK_QUEUE` consumer is open. It could be in filter (one Worker consumes its own queue), or the storage project could produce events into it. Phase 0 declares the producer only.

## Key Decisions
- ✅ Binding names are unique per Worker and say their type or purpose (owner: "use the Cloudflare design")
- ✅ `Token` DO class lives in pay; filter references it with `script_name` (owner OK)
- ⏸️ `DELIVER_QUEUE` and `MESSAGES/stage/` exist only if delivery uses the API mode. Phase 0 declares them anyway, because removing them later is cheap.

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- New bindings (planned, phase 9): `PAY_DB` (D1, pay) for payment data (R6-01); admin routes `/admin/…` on pay behind Cloudflare Access for operator actions and status (release-recovery, Round 8); `DIR_DB` bound to pay so release re-resolves the destination (R6-15); a rate limiter on pay and a Host check against the recipient domain (R6-22); an external canary for throw→421 (R6-18).
- Built in Round 7: var `CHAIN_RPC_URL` on pay (R6-05); R2 lifecycle `released-30d` for release markers (R6-02).
- **Onboarding (EVO-10).** A domain's `pay.<domain>` route needs a deploy today, against "per-domain config only as rows". Planned: one route per zone added by API at onboarding, and a drain step (held and paid mail) before offboarding.

## Relationships
- Depends on: [challenge-flow](../challenge-flow/README.md), [delivery](../delivery/README.md)
- Used by: [repo-scaffold](../repo-scaffold/README.md), [d1-schema](../d1-schema/README.md)
