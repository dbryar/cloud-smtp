# pay-worker

**Level**: 🏘️ Neighborhood · **Complexity**: 🟨 Moderate · **Status**: 🟡 Stable (Round 4, built) · **Phase**: 5
**Last Updated**: 2026-12-06

## TL;DR

The pay Worker is a fetch Worker that answers HTTP 402 in the x402 style. It runs payment adapters behind a trait (mock first) and owns the `Token` Durable Object, so paying and consuming a token is one atomic step. No Go route compatibility is required.

> **Round 3 (2026-12-06), from the [abuse model](../challenge-flow/abuse-model.md) and the owner:** two payment paths, chosen per token by its MTA domain.
> - **Direct (transitional):** the link in the bounce opens a page where a person can pay, as in the phase 1–2 tests. Draft 6.2.2: served from the recipient domain; it shows the recipient, the time received, the price and the expiry so the sender recognizes their own message; capped at $1; payment is **x402 from the person's own wallet only** (USDC on Base first).
> - **Sending service (end state):** if the token's MTA domain publishes an ECONFRI payment key (`_econfri`, RFC 9421 HTTP Message Signatures), direct payment is refused. `POST /t/{token}/pay` must be signed with that key, and a browser only gets an explanation. The sending service matches the bounce to mail it sent before showing its user anything (draft 6.2.1).
> - Direct payment retires provider by provider as each one publishes its key.

## Design sketch

| Route | Returns |
|---|---|
| `GET /t/{token}` | 402 + price, currency, adapters, expiry (JSON for sending services); for browsers, the direct-payment page, or an explanation only if the sender's service publishes a key; 200 once paid |
| `POST /t/{token}/pay` | Payment proof (signed by the sending service when its MTA domain publishes a key); 200 and release/whitelist-once on verify |

`Token` DO states: `pending → paid → consumed`, or `expired` after 7 days. On `paid`, what happens depends on [challenge-flow](../challenge-flow/README.md): release the held copy to delivery (B, C), or mark the token so the next send passes (A, C).

Adapter trait: `name()`, `challenge(token, price) -> Challenge`, `verify(token, proof) -> Result`. Mock adapter for tests.

### Payment rail

> **Owner decision (Round 3, 2026-12-06): x402 token exchange from supported wallets only. No cards, no bank rails, no exceptions, at any stage, including for people who don't have a wallet.** A genuine ECONFRI payment never involves entering card details, which is what lets "any page asking for a card is fake" hold from the first pilot ([abuse model](../challenge-flow/abuse-model.md)). Other chains or assets join only as x402 networks.

### First rail (Round 2 proposal, confirmed Round 3)

The owner wants a simple, very cheap coin that is easy to integrate and not politically loaded. BSV is ruled out.

**Proposal: x402 with USDC on Base.**
- x402 is an open protocol for paying over HTTP 402. Coinbase started it, and Cloudflare co-founded the x402 Foundation and supports it in its Agents SDK. It matches the 402 barrier exactly, and ECONFRI-aware MTAs could pay without a person.
- USDC is a dollar stablecoin, so 0.0001 USD stays 0.0001 USD. With 6 decimals, that is 100 base units.
- On Base, a payment settles in seconds. The payer signs an EIP-3009 authorization, and a facilitator submits it and pays the gas, so the sender needs no ETH.

| Candidate | Why not first |
|---|---|
| Solana USDC (x402 supports it too) | Equal second choice; add later as a second x402 network |
| Hedera HBAR | Only if reachable as an x402 network |
| Nano | Not x402; excluded |
| Lightning (BTC) | Not x402; excluded by the Round 3 rule |
| BSV | Ruled out by owner (political) |

**Spike (phase 5)**: confirm the facilitator accepts a 100-unit (0.0001 USDC) payment and what it charges per settlement. If settlement costs more than the payment, that's acceptable: the barrier is the willingness to pay, not revenue. Otherwise batch: let a sender prepay a small balance (e.g. 0.01 USD) that the `Token` DO draws down.

## As built (phase 5, 2026-12-06)

```mermaid
sequenceDiagram
    participant S as Sending MTA
    participant F as filter
    participant R2 as R2 held/
    participant T as Token DO
    participant P as pay Worker
    participant X as x402 facilitator
    participant Q as release queue
    S->>F: message (score in challenge band)
    F->>R2: held/<token>/<msg>.eml + delivery metadata
    F->>T: POST /hold
    T-->>F: Held {total, count} or Duplicate
    F-->>S: 555 ECONFRI 402 price=<total> token pay=https://pay.<rcpt-domain>/t/<token>
    Note over S: person opens the link from the bounce
    P->>T: GET /state
    P-->>S: 402 PAYMENT-REQUIRED (page for browsers)
    S->>P: POST /t/<token>/pay PAYMENT-SIGNATURE (EIP-3009, wallet-signed)
    P->>T: POST /begin {amount}
    P->>X: /verify, then /settle
    P->>T: POST /end {payment} → released messages
    P->>Q: one job per message
    Q->>R2: read, rewrite From, send_email to the verified destination, delete
```

- **Rail:** x402 v2, `exact` scheme, USDC on Base Sepolia (`eip155:84532`, contract `0x036C…CF7e`, EIP-712 `USDC`/`2`, checked on-chain), through the public `x402.org/facilitator` (no API key). One micro-USD is one USDC atomic unit.
- **Token DO** (`core::token`): several messages can wait under one token (same MTA domain, sender and recipient). The 402 quotes their total, and one payment releases them all. `begin` checks the amount equals the current total (a message held since the quote gives `amount_changed`) and locks for 120 s so two payments can't both settle. Released Message-ID hashes are kept for a week, so a resend is accepted and dropped. A message within 15 minutes of expiry is no longer payable, so the expiry cron can't delete a copy just paid for.
- **Release** (`core::release`): the filter can't forward after the email handler returns, so the pay Worker re-sends through `send_email` from `released@<rcpt-domain>`. From becomes `"<name> via <rcpt-domain>"`, the original From goes to Reply-To (unless one exists) and `X-Original-From`, and the body is kept byte for byte. `send_email` refuses a message with any header field outside [its allowlist](https://developers.cloudflare.com/email-service/reference/headers/) ("invalid headers set", found in H4), so only structural, threading and display fields are copied; trace, authentication and the sender's own extension fields are dropped. Cloudflare also sets its own Message-ID, so the original goes in `X-Original-Message-ID`. Cloudflare DKIM-signs for the recipient domain, which aligns with the new From. API-mode domains are staged as the filter would.
- **Release retries:** 60 s apart, 20 tries. **Open before mainnet:** a release that fails every try leaves the sender charged and the message undelivered. Designed in its own concept, [release-recovery](../release-recovery/README.md) (phase 9, not built): a settlement journal, per-message release states, a dead-letter queue, and refunds to the paying address with deterministic EIP-3009 nonces.
- **Sending-service path** (`core::httpsig`, draft 6.2.1): if `_econfri.<mta-domain>` has the policy record `v=ECONFRI1`, direct payment is refused and the page only explains. A payment must carry an RFC 9421 signature (Ed25519) over `@method`, `@target-uri` and `payment-signature`, with `keyid="<selector>._econfri.<mta-domain>"` under the token's own MTA domain and `created` within 300 s; the key comes from that TXT record. Verified in H6 with `tools/econfri-agent`.
- **Facilitators:** `FACILITATOR_URL` is an ordered list. Settlement fails over to the next when one fails (H5: the public x402.org facilitator ran out of gas). Safe because an EIP-3009 nonce can be spent once.
- **Direct cap:** totals above 1 USD can't be paid directly.
- **Receipts:** `payment_receipts`, one row per settlement transaction (`migrations/rep/0002_payment_receipts.sql`).
- **Facilitator failures:** the token reopens; an unknown settle outcome is safe to retry because the EIP-3009 nonce can only be spent once. *Current behaviour; superseded by [release-recovery](../release-recovery/README.md) (phase 9): an unknown outcome keeps the token locked until the reconciler checks the chain, because the payment may have gone through.*

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-02, built.** The release job writes a `released/<token>/<id>` marker before deleting the copy; a missing copy without a marker is an error and is retried, never acknowledged as done.
- **R6-04, built.** `/begin` fixes the quoted set (`Settling{since, ids}`); `/end` releases exactly that set, even if a message neared expiry meanwhile; messages held during settlement wait for the next quote. Stored state has field defaults, so older state still loads (EVO-6).
- **R6-05, built.** When no facilitator confirms a settlement, the Worker asks the USDC contract (`authorizationState`) before saying nothing was charged. Spent: treated as paid and released. Unspent: reopened. Can't tell: "don't pay again", and the token stays locked until its settlement timeout (phase 9's reconciler replaces the timeout).
- **R6-07.** Any `v=ECONFRI*` policy means the service pays; a positive policy is cached in KV for 30 days, and a DoH failure with a cached positive fails closed. Draft 6.2.1 adds version, revocation and testing-flag rules.
- **R6-08.** Released copies carry the hold-time `X-Edge-Mail-*` verdict headers and `X-ECONFRI-Paid`; the display name drops `<`, `>` and `@`.
- **R6-12, owner decision: quoted set.** The 402 JSON lists each message in the quote (key, received, price, expiry) and the expiry; payment covers exactly that list; a payer may pay all or a subset; the direct page pays the listed set up to the cap. The reference agent confirms the set, matching every message, not one bounce's price.
- **R6-15.** Release re-resolves the destination from `DIR_DB`.
- **R6-20.** `_econfri.<customer>` may be a CNAME to the provider's policy, and the key id may then sit under the provider's domain.
- **R6-25.** Per-facilitator `/supported`, auth secret and fee field; failover continues past a capability error.
- **R6-26.** API-mode release uses the filter's `stage` message shape with the resolved recipient and no rewrite.

## Page wording by challenge reason (2026-12-08)

**Owner decision:** the direct page says why the payment is asked for, and never "doesn't know you yet". Unknown senders start at the gate threshold and aren't challenged, so that text was wrong for every real challenge.

- Each hold records a `reason`: `reputation` (the only one today: the score is below the threshold from history or weak authentication) or `first_contact_volume` (an unknown sender past the first-contact allowance, at the base price; issued once the allowance is built).
- The page words itself from the reasons of the messages in the quote: allowance wording only if every message is `first_contact_volume`, otherwise reputation wording.
- Reputation: "*rcpt*'s mail server asks a payment before it delivers mail from you, because of how mail from you has been received before. The price reflects that history."
- Allowance: "*rcpt*'s domain hasn't had mail from you before, and you've written to several of its addresses, so its mail server asks a small payment for this one, like postage."
- The page doesn't say that payment leaves reputation unchanged. It's true, but reads as a threat to a legitimate sender. Telling a sender that history set the price reveals nothing new: the price already follows the score.

## Relationships
- Depends on: [gate-economics](../gate-economics/README.md), [challenge-flow](../challenge-flow/README.md)
