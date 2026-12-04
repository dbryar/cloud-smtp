# pay-worker

**Level**: 🏘️ Neighborhood · **Complexity**: 🟨 Moderate · **Status**: 🟠 Evolving (Round 1) · **Phase**: 5
**Last Updated**: 2026-12-04

## TL;DR

The pay Worker is a fetch Worker that answers HTTP 402 in the x402 style. It runs payment adapters behind a trait (mock first) and owns the `Token` Durable Object, so paying and consuming a token is one atomic step. No Go route compatibility is required.

## Design sketch

| Route | Returns |
|---|---|
| `GET /t/{token}` | 402 + price, currency, adapters, expiry (JSON for clients, HTML for people); 200 once paid |
| `POST /t/{token}/pay` | Adapter-specific payment proof; 200 and release/whitelist-once on verify |

`Token` DO states: `pending → paid → consumed`, or `expired` after 7 days. On `paid`, what happens depends on [challenge-flow](../challenge-flow/README.md): release the held copy to delivery (B, C), or mark the token so the next send passes (A, C).

Adapter trait: `name()`, `challenge(token, price) -> Challenge`, `verify(token, proof) -> Result`. Mock adapter for tests.

### First rail (Round 2 proposal)

The owner wants a simple, very cheap coin that is easy to integrate and not politically loaded. BSV is ruled out.

**Proposal: x402 with USDC on Base.**
- x402 is an open protocol for paying over HTTP 402. Coinbase started it, and Cloudflare co-founded the x402 Foundation and supports it in its Agents SDK. It matches the 402 barrier exactly, and ECONFRI-aware MTAs could pay without a person.
- USDC is a dollar stablecoin, so 0.0001 USD stays 0.0001 USD. With 6 decimals, that is 100 base units.
- On Base, a payment settles in seconds. The payer signs an EIP-3009 authorization, and a facilitator submits it and pays the gas, so the sender needs no ETH.

| Candidate | Why not first |
|---|---|
| Solana USDC (x402 supports it too) | Equal second choice; add later as a second x402 network |
| Hedera HBAR | Cheap and fast, but its own SDK and account model; less tooling for HTTP 402 |
| Nano | Feeless, but niche and volatile; no 402 tooling |
| Lightning (BTC) | Needs a node or custodian; invoice flow is heavier |
| BSV | Ruled out by owner (political) |

**Spike (phase 5)**: confirm the facilitator accepts a 100-unit (0.0001 USDC) payment and what it charges per settlement. If settlement costs more than the payment, that's acceptable: the barrier is the willingness to pay, not revenue. Otherwise batch: let a sender prepay a small balance (e.g. 0.01 USD) that the `Token` DO draws down.

## Relationships
- Depends on: [gate-economics](../gate-economics/README.md), [challenge-flow](../challenge-flow/README.md)
