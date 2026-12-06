# challenge-flow

**Level**: 🛣️ Highway · **Complexity**: 🟥 Critical · **Status**: 🟠 Evolving (Round 3, option D removed; abuse spike open) · **Phases**: 3–5

> **Round 2 decision (owner, 2026-12-04): Option C, reject and hold.** The held copy lives for at most **7 days, a hard cap** in code. The owner finds even that generous, so the configured TTL (`gate.hold_ttl_hours` in `config:v1`) defaults to **72 h**, may be set lower, and is clamped to 168 h. R2 lifecycle on `held/` is 7 days as a backstop. The `Token` DO alarm deletes the held object at the configured TTL. Remaining open: the reject-text spike, unknown-recipient handling, and the `mta_domain` definition.
>
> **Round 3 decision (owner, 2026-12-06): hybrid of C and D.** Authenticated senders get D, the gentler path: a temporary failure (the sender's server keeps the message and retries) plus one `reply()` with the 402 link. Outright authentication failures get C: a permanent `setReject` with the 402 reason plus a held copy. The dividing line is **DMARC pass**, meaning SPF or DKIM passes *and* aligns with the From domain. Two reasons: `reply()` only works for DMARC-passing mail, and an unaligned SPF/DKIM pass proves nothing about the From address. C stays available as a config switch in case Cloudflare stops turning handler errors into 4xx.
>
> **Round 3 reversal (owner, 2026-12-06): no payment-request emails.** The option D reply is removed. "If the service doesn't handle it, then that is on the service provider." Every challenge is now option C: a permanent reject carrying the 402 reason, plus a held copy. A 402 is issued only when SPF passed for the envelope sender; otherwise the message gets the generic reject, so a forged return path can't receive a genuine payment request. The pay link stays in the reject text and must be on the recipient's own domain. Thrown errors (4xx) are still used for greylisting, rate limits and internal failures. Abuse analysis: [abuse.md](abuse.md).
>
> **Phase 3 live test (2026-12-06):** option D works end to end. `reply()` from the recipient address (`test@`) reached Gmail with the pay link, and the error thrown right after it kept the original in Gmail's queue. The reply is sent once per token (`ch:v1:<token>` in `CACHE`, kept for the hold TTL); later retries only throw. If a reply can't be sent (no Message-ID, or `reply()` refuses), the filter falls back to option C. Option C stores the held copy with `expires_at` metadata (since phase 5 at `held/<token>/<message key>.eml`, so several messages can wait under one token), and a 15-minute cron deletes expired copies. *Phase 9 ([release-recovery](../release-recovery/README.md)):* once paid, a copy moves to `paid/`, outside this expiry and the 7-day cap, which apply to unpaid mail only.
**Last Updated**: 2026-12-06

## TL;DR

This concept decides what happens to a sender scoring from 5 to under 50. In ECONFRI the answer is "retry with payment". On a raw SMTP server that is a 450 at RCPT TO. Email Routing can only `setReject`: a **permanent** error after DATA. So the sending MTA never retries by itself. This concept picks how the 402 barrier works under that limit. It is the item the owner asked CDS to settle.

## Problem

- The economic model depends on the sender being *willing to pay to get past the barrier*. The barrier has to be visible to the sender and cheap to clear.
- Platform facts (📚 Cloudflare Email Workers docs): `setReject(reason)` is 5xx only, with no 4xx and no RCPT hook. `reply()` works only for DMARC-passing mail, once per message. `forward()` works only to verified destinations.
- An automated sender (an ECONFRI-aware MTA) needs a machine-readable signal. A human needs a link.

## Options

| | A. Reject for retry | B. Hold and release (source doc) | C. Reject and hold |
|---|---|---|---|
| Filter does | `setReject` with a structured 402 reason (price, token, URL) | Store in `held/`; DMARC pass → `reply()` with link; DMARC fail → `setReject` with link | Store in `held/` **and** `setReject` with the structured 402 reason |
| Sender sees | A bounce (DSN) carrying the 402 signal | DMARC pass: nothing bounces, a reply arrives. DMARC fail: a bounce | A bounce carrying the 402 signal |
| After paying | Sender resends; the paid token lets it through | Held copy released; no resend | Held copy released; a resend is also accepted, deduplicated by Message-ID |
| Matches ECONFRI "retry with payment" | ✅ closest | ❌ no retry | ✅ |
| Works for automated MTAs | ✅ if they parse the reason | ⚠️ reply() goes to a mailbox, not the MTA | ✅ |
| Storage cost for spam that never pays | none | `held/` for 7 days | `held/` for 7 days |
| Backscatter risk | The bounce is sent by the sender's own MTA (not us), so none from us | None (reply only to DMARC pass) | None from us |
| Message lost if sender gives up | Yes (it was rejected) | No until expiry | No until expiry |

### Option D, found in the Round 3 spike: real "deny for retry"

The spike showed that **throwing from the email handler gives the sender a temporary failure** (4xx). Gmail retried the same message 6 minutes later. The exact reply is `421 4.3.0 Upstream error, please check https://developers.cloudflare.com/email-routing/postmaster ...`, and Gmail's "delivery incomplete" notice said it would keep retrying for about 2 days in all. That is ECONFRI's original model, which the source doc assumed Email Routing couldn't do. The 4xx carries **no text of ours**, so the payment link has to travel separately:

| Sender | First attempt | While unpaid | After paying |
|---|---|---|---|
| DMARC pass | Throw (4xx) + one `reply()` carrying the 402 link | Each retry throws again | The next retry is accepted; no held copy needed |
| DMARC fail or none | `setReject` with the 402 reason (permanent; as option C, with a held copy) | — | Held copy released |

What D adds:
- No held copy for authenticated senders: the sender's own queue holds the message, typically for up to 5 days.
- **Greylisting comes back**: throw on the first attempt from an unknown sender and accept the retry. Spam tools that don't retry never get through.

Risks:
- The behaviour is **undocumented**, and Cloudflare could change it. Option C stays as the fallback, behind a config switch.
- Each retry runs the Worker again, so it costs a little CPU. Cheap header checks keep that small.
- The payment window is whatever the sender's queue lifetime is: about 2 days for Gmail (observed), 5 days for a default Postfix.
- The sender sees a generic Cloudflare "Upstream error" and a link to Cloudflare's postmaster page, not ours. Our `reply()` has to explain it.
- `421` is a connection-level code, so some MTAs may close the connection and retry the whole batch. That's harmless, because each recipient is evaluated again.
- ~~Whether D replaces C for DMARC-passing senders is an owner decision.~~ Decided 2026-12-06: hybrid, see the top of this page.

**Structured reason (A and C)**: there are no custom SMTP headers on a reject, so the "payment header" has to live in the reason text. Proposal:

```
ECONFRI 402 price=0.000252 USD token=<hex> pay=https://pay.example/t/<hex>
```

**Spike result (2026-12-04):** Cloudflare sends this as `555 5.7.1 <reason>. <ref-id>`, so the reason must not carry its own status code, and a parser should match `ECONFRI 402` anywhere in the reply. Gmail (1,000 chars) and Postfix (2,000 chars) delivered it untruncated in the DSN. RFC 5321 limits reply lines to 512 octets, so price, token and link come first and stay short.

An ECONFRI-aware MTA can parse it, pay and retry automatically. A human reads the URL in the DSN.

**Round 1 leaning**: **C**. It keeps the "deny for retry with a payment signal" the owner described and is machine-actionable. The held copy means a human sender needn't resend. Spike first: how much of the reason text Email Routing passes to the sending MTA, and whether sending MTAs keep it in the DSN.

## Unchanged invariants
- First contact is free. Gate at 50, reject floor at 5. Payment never buys reputation; only what happens to the message moves the score.
- An unknown recipient gets the same text as an under-5 sender (no mailbox oracle). Open: under option A/C, does an unknown recipient get a *fake* 402, to keep the two indistinguishable?
- Expiry: held mail and unpaid tokens last 7 days.

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-02, built.** The filter asks the Token DO before writing the held copy, so a resend of a paid message never deletes or overwrites the copy the release job needs (this lost one paid message in H6). If the copy can't be written, the hold is withdrawn (`/unhold`).
- **R6-09, owner decision (2026-12-07): keep direct payment in the pilots, with mitigations.** The page and the draft name the only genuine request (an EIP-3009 `TransferWithAuthorization` up to the cap, never a `Permit` or approval); the payee address is published in DNS under the recipient domain (`_econfri-pay.<domain>` TXT) so wallets and services can check it; an operator switch per domain; signature capture is added to the abuse model as a scenario and its reports are a tripwire for retiring direct payment.
- **R6-12, owner decision (2026-12-07): quoted set.** The 402's price is the total of the messages it quotes; the JSON lists them. A hold that would take its own quote over the direct cap is rejected generically.
- **R6-17.** Expired held copies are deleted by each token's DO alarm, not by listing all of `held/`; the cron becomes a backstop over a time-bucketed index.
- **R6-22.** Every non-payable state gives the same 404; the pay link carries a per-challenge secret that appears only in the SMTP reply, so a token derived from a guessed sender and recipient reveals nothing.
- **R6-24.** A per-domain `direct_payment` switch; the filter checks `_econfri` (cached) and gives the generic reject when nobody could pay (stage 3, or a policy with no key), instead of a 402 that can't be paid.

## Relationships
- Depends on: [gate-economics](../gate-economics/README.md) (price, token), [pay-worker](../pay-worker/README.md)
- Drives: [worker-topology](../worker-topology/README.md) (`MESSAGES/held/`, `CHALLENGE_MAIL`), [filter-pipeline](../filter-pipeline/README.md)

## Open Questions
- 🔴 **Blocking**: A, B or C?
- ⏸️ Unknown recipients: real reject or fake 402?
- ⏸️ Spike: does `setReject` reason text survive into the sending MTA's DSN, and at what length?
