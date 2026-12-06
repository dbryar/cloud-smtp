# pay-worker

**Level**: 🏘️ Neighborhood · **Complexity**: 🟨 Moderate · **Status**: 🟠 Evolving (Round 1) · **Phase**: 5
**Last Updated**: 2026-12-04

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

## Relationships
- Depends on: [gate-economics](../gate-economics/README.md), [challenge-flow](../challenge-flow/README.md)
