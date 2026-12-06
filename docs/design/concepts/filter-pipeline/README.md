# filter-pipeline

**Level**: 🛣️ Highway · **Complexity**: 🟧 Complex · **Status**: 🟠 Evolving (Round 1) · **Phase**: 3
**Last Updated**: 2026-12-06

## TL;DR

One `#[event(email)]` call runs cheap header checks first and reads the body only for mail that survives them. Cloudflare's own checks run before the Worker: RBL, DMARC policy, and SPF-or-DKIM required. Carried over from the source doc with storage removed.

## Steps

1. **Cloudflare first** (free): RBL-listed IPs, DMARC policy failures, and mail passing neither SPF nor DKIM are rejected before the Worker runs.
2. **Recipient** against `DIR_DB`. Unknown recipients get the same response as a rejected sender.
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
- **Triplet:** `(sender identity, envelope from, rcpt)`. The sender identity is the DMARC-aligned domain when DMARC passes. Big senders such as Gmail retry from a different IP, so the IP is no use there. Without DMARC, the identity is the client network: the `/24` for IPv4, the `/64` for IPv6.
- **Timings (config, `config:v1`):** retries are accepted from 1 min after the first attempt until 24 h after it. A passed triplet is remembered for 35 days and refreshed on each delivery.
- **Store:** `CACHE` KV with TTLs. One key per triplet holds `first_seen`; on a pass it is rewritten as `passed`. KV is eventually consistent, so a retry that lands at another location within about 60 s may be greylisted a second time. That's harmless.
- **Order with the 402 gate:** the greylist runs before scoring. A retry that passes the greylist then goes through the gate as normal, so a DMARC-pass sender scoring 5 to under 50 gets the option D path (another temporary failure plus the `reply()` with the pay link).
- **Shadow mode:** log only, never throw.

## Risks
- CPU limit on large bodies: parse headers in the handler, and stream the body only when rules need it.
- `smtp.remote-ip` absent → IP weight 0, rate-limit on sender only (spike in phase 1).

## Relationships
- Depends on: [scoring-core](../scoring-core/README.md), [gate-economics](../gate-economics/README.md), [challenge-flow](../challenge-flow/README.md), [delivery](../delivery/README.md)
