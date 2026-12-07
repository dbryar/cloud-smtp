# filter-pipeline

**Level**: 🛣️ Highway · **Complexity**: 🟧 Complex · **Status**: 🟡 Stable (Round 3, built) · **Phase**: 3
**Last Updated**: 2026-12-07

## TL;DR

One `#[event(email)]` call runs cheap header checks first and reads the body only for mail that survives them. Cloudflare's own checks run before the Worker: RBL, DMARC policy, and SPF-or-DKIM required. Carried over from the source doc with storage removed.

## Steps

1. **Cloudflare first** (free): RBL-listed IPs, DMARC policy failures, and mail passing neither SPF nor DKIM are rejected before the Worker runs.
2. **Recipient** against `DIR_DB`: one batched query over the domain, the address (plus tag removed), the alias, the catch-all alias (local part `*`, naming a collector) and the lists. Nothing is set up per address in Cloudflare; each zone has one catch-all route to the Worker. **We never act as an oracle for which addresses exist** (owner, 2026-12-07): an unknown recipient goes through the rate limits and the greylist exactly like a real mailbox, and is rejected only after them, with the one policy text every reject uses (`message refused by recipient policy`), never a challenge. In shadow mode, which doesn't defer, an unknown recipient is rejected at once, since there is no mailbox to deliver to.
3. **Client IP** from `smtp.remote-ip` in the *first* (trusted) Authentication-Results header. Then our own block list and Spamhaus DQS over its HTTPS API (ZEN for the IP, DBL for the sender domain; `404` = clean), cached in `CACHE`. Cloudflare's own RBL check runs first, so DQS is a second opinion for what gets past it. PBL listings (`1010`/`1011`) are only a score signal, since some legitimate senders sit on PBL ranges.
4. **Rate limit** per IP and per envelope sender (`IP_LIMITER`, `SENDER_LIMITER`).
4a. **Greylist** new or unknown senders (see [Greylisting](#greylisting)): throw on the first attempt, so the sender gets a temporary failure, and carry on with the retry.
5. **Auth** from the trusted Authentication-Results header; DKIM key fingerprint fetched for identity.
6. **Score** with the five-signal trust scorer, decay on read. Under 5: reject here, without reading the body.
7. **Body checks**: parse MIME (`mail-parser`) for phishing and content rules.
8. **Gate**: 50+ or a paid token → accept. 5 to under 50 → [challenge-flow](../challenge-flow/README.md). Under 5 → reject.
9. **Deliver** via [delivery](../delivery/README.md).
10. **Feedback**: outcome to `FEEDBACK_QUEUE`.

## Greylisting

**Owner decision, 2026-12-06:** greylist at the edge for new or unknown senders. The legacy server's own greylisting and postscreen after-220 tests get turned off, so mail is only delayed once.

- **Mechanism:** throw from the handler. Cloudflare returns `421 4.3.0` and the sender retries; this was confirmed in the spike (Gmail retried after 6 min).
- **Who counts as known** (skips the greylist): a sender with a reputation record (`sender_scores` or `domain_scores`), a sender on the domain's allow list (`sender_lists`), a paid token, or a triplet that already passed.
- **Key:** with a DMARC pass, `(aligned domain, rcpt)`; otherwise the triplet `(client network, envelope from, rcpt)`, the network being the `/24` for IPv4 and the `/64` for IPv6. Big senders such as Gmail retry from a different IP, so the IP is no use for authenticated mail. The envelope sender is left out of the authenticated key because services that send one-time codes use a new return path per message (for example `bounces+<id>-…@em.example.com`): with it in the key, a "send me a new code" resend was a new triplet and was deferred again, and only the service's own retry, on its schedule, got through (owner, 2026-12-08). Dropping it costs little, since the domain is authenticated. Still not covered: a code sent without DMARC by a system that never retries; the recipient can allow that sender.
- **Timings (config, `config:v1`):** retries are accepted from 1 min after the first attempt until 24 h after it. A passed triplet is remembered for 35 days and refreshed on each delivery.
- **Store:** `CACHE` KV with TTLs. One key per triplet holds `first_seen`; on a pass it is rewritten as `passed`. KV is eventually consistent, so a retry that lands at another location within about 60 s may be greylisted a second time. That's harmless.
- **Order with the 402 gate:** the greylist runs before scoring. A retry that passes the greylist then goes through the gate as normal, so a sender scoring 5 to under 50 gets the 402 reject (option C), provided SPF passed for the envelope sender. No payment request is ever sent by email ([challenge-flow abuse](../challenge-flow/abuse.md)).
- **Unknown recipients are greylisted too**, so a first attempt gets the same `421` whether or not the mailbox exists. This costs a KV write per new triplet in a dictionary attack; the IP and sender rate limits bound it.
- **Shadow mode:** log only, never throw.

## As built (phase 3, 2026-12-06)

Pure decisions live in `crates/core` (`config`, `greylist`, `verdict`, `feedback`, `lists`); I/O in `crates/filter` (`pipeline`, `store`, `spamhaus`, `challenge`, `deliver`).

```mermaid
flowchart TD
    A[Email in] --> B{Domain row?}
    B -- no --> R[Generic reject]
    B -- yes --> C[Parse, auth, identity, token]
    C --> D[Rate limits, D1 reputation and lists]
    D --> E{early: rate limit, greylist, then recipient}
    E -- limited or greylisted --> T[Throw: 421, sender retries]
    E -- unknown recipient --> R
    E -- pass --> F[Spamhaus, trust, phishing, rules]
    F --> G{decide}
    G -- deliver --> H[Forward or stage for API]
    G -- reject --> R
    G -- challenge, SPF pass --> J[Hold copy in R2, 402 reject]
    G -- challenge, no SPF pass --> R
    H --> K[Outcome to FEEDBACK_QUEUE]
    R --> K
```

- **Shadow vs enforce** is per domain (`domains.filter_mode`, new domains start in shadow). Shadow always delivers and adds `X-Edge-Mail-Shadow` with the would-be verdict; if the analysis itself fails, it still delivers. Enforce throws on any internal error, so mail is retried, never lost.
- **Known sender** (skips the greylist): any of sender, domain or composite score rows, or an allow-list entry.
- **Feedback** is consumed by the filter itself with `max_concurrency = 1`. The event row and the score writes are one D1 batch, and an event already recorded (message, recipient, outcome) is skipped. Shadow mode records the would-be outcome with source `shadow`.
- **Config** is `config:v1` in `CONFIG` KV (`crates/core/src/config.rs`); absent means defaults, a typo is logged and falls back to defaults.
- **Body checks** (links, attachments) run on messages up to 1 MiB; larger ones are scored on headers only.
- **Not yet**: paid-token check (phase 5, the `Token` Durable Object), DKIM key fingerprint, rule `hit_count` updates, the API-mode consumer (storage project).

## Risks
- CPU limit on large bodies: parse headers in the handler, and stream the body only when rules need it.
- `smtp.remote-ip` absent → IP weight 0, rate-limit on sender only (spike in phase 1).

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-03, built.** In shadow mode a would-be greylist or rate-limit defer no longer stops the analysis: it's noted (`X-Edge-Mail-Shadow: <verdict>; would_defer=greylist`) and the message is scored, so first contacts are measured in the shadow period. H1 data from before 2026-12-07 has unscored first contacts.
- **R6-08.** Decide order: a message with phishing findings, or a quarantine or block rule, is rejected or quarantined, never challenged, because payment must not launder it. The verdict, score and rule are stored with a held copy so release can carry them.
- **R6-11.** A challenge records a `challenged` event (no score change). An unpaid hold that expires gives a small penalty, once per token (sent by the pay Worker's expiry). A paid release records a neutral `delivered_paid` event carrying the sender's identity keys, so complaints about released copies count against the real sender. Payment never buys reputation (owner, 2026-12-07).
- **R6-16.** The complaint lookup runs only for complaints, on a `complaints` table; the consumer aggregates events per identity in a batch and upserts once, so its concurrency can be raised; it gets a dead-letter queue.
- **R6-18.** A daily external canary sends a greylisted probe and alerts if it isn't retried (Cloudflare's undocumented throw→421 changed). Config `on_internal_error: throw | deliver`. The directory lookup moves inside the shadow-safe path.
- **R6-19.** All `dkim=` clauses are parsed; the MTA domain is the organizational domain of the passing signature aligned with the MAIL FROM organization.
- **R6-23.** A config that fails to parse keeps the last valid config, not the defaults; unknown fields are ignored with a warning; a TTL change applies to new holds only.
- **R6-01.** A retention job prunes `feedback_events` (see d1-schema).

## Relationships
- Depends on: [scoring-core](../scoring-core/README.md), [gate-economics](../gate-economics/README.md), [challenge-flow](../challenge-flow/README.md), [delivery](../delivery/README.md)
