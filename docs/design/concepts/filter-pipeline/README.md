# filter-pipeline

**Level**: 🛣️ Highway · **Complexity**: 🟧 Complex · **Status**: 🟠 Evolving (Round 1) · **Phase**: 3
**Last Updated**: 2026-12-04

## TL;DR

One `#[event(email)]` call runs cheap header checks first and reads the body only for mail that survives them. Cloudflare's own checks run before the Worker: RBL, DMARC policy, and SPF-or-DKIM required. Carried over from the source doc with storage removed.

## Steps

1. **Cloudflare first** (free): RBL-listed IPs, DMARC policy failures, and mail passing neither SPF nor DKIM are rejected before the Worker runs.
2. **Recipient** against `DIR_DB`. Unknown recipients get the same response as a rejected sender.
3. **Client IP** from `smtp.remote-ip` in the *first* (trusted) Authentication-Results header. Then our own block list and extra DNSBLs over DoH, cached in `CACHE`.
4. **Rate limit** per IP and per envelope sender (`IP_LIMITER`, `SENDER_LIMITER`).
5. **Auth** from the trusted Authentication-Results header; DKIM key fingerprint fetched for identity.
6. **Score** with the five-signal trust scorer, decay on read. Under 5: reject here, without reading the body.
7. **Body checks**: parse MIME (`mail-parser`) for phishing and content rules.
8. **Gate**: 50+ or a paid token → accept. 5 to under 50 → [challenge-flow](../challenge-flow/README.md). Under 5 → reject.
9. **Deliver** via [delivery](../delivery/README.md).
10. **Feedback**: outcome to `FEEDBACK_QUEUE`.

## Risks
- CPU limit on large bodies: parse headers in the handler, and stream the body only when rules need it.
- `smtp.remote-ip` absent → IP weight 0, rate-limit on sender only (spike in phase 1).

## Relationships
- Depends on: [scoring-core](../scoring-core/README.md), [gate-economics](../gate-economics/README.md), [challenge-flow](../challenge-flow/README.md), [delivery](../delivery/README.md)
