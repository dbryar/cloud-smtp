# gate-economics

**Level**: 🏘️ Neighborhood · **Complexity**: 🟦 Simple · **Status**: 🟡 Stable (Round 1) · **Phase**: 2
**Last Updated**: 2026-12-04

## TL;DR

Price is a convex function of score below the gate, at microtransaction scale, held as integer micro-USD with no rounding to cents. The point is the sender's *willingness* to pay past the 402 barrier, not the amount. Tokens hash with a single-pipe separator.

## Problem (found Round 1)

Go computed `0.001 · e^(9.21·(1 − s/50))` and **rounded to cents**. That gave $0.00 for scores 45 to 49, a free gate. It also didn't match the doc's claimed range (Go: $1.58 at 10, $10.00 at 0; doc: "about 500 USD at 10").

## Design

```latex
\text{price}(s) = \max\left(1,\ \left\lceil B \cdot e^{k (1 - s/T)} \right\rceil\right)\ \mu\text{USD}, \quad 0 \le s < T
```

| Parameter | Default | Source |
|---|---|---|
| `T` gate threshold | 50 | KV `config:v1` |
| `B` base price at the threshold | 100 µUSD (0.0001 USD) | KV |
| `k` steepness | 9.21 (= ln 10 000, so the price at s = 0 is 10 000 × B) | KV |

Indicative prices with the defaults: 49 → 0.00012 USD, 45 → 0.00025, 40 → 0.00063, 20 → 0.025, 10 → 0.16, 5 → 0.40, 0 → 1.00. The scale only needs to be roughly right, and all three parameters are tunable. Each adapter can apply its own minimum (card can't charge 0.0001 USD; x402 can).

### Token

```
token = hex(sha256(lower(mta_domain) | "|" | lower(mail_from) | "|" | lower(rcpt_to)))
```

A single `|` replaces Go's `||` (owner: `||` reads as OR).

**Unambiguity (Round 2):** a plain separator lets fields shift, e.g. `("a|b", "c", "d")` and `("a", "b|c", "d")` hash the same. Go's `||` had the same flaw. A local part may legally contain `|`, so `mail_from` keeps it. `mta_domain` (a domain) and `rcpt_to` (our own validated address) must not, and `token_hash` returns `None` if they do. The first and last `|` are then always the field boundaries. Implemented in `crates/econfri/src/gate.rs` with tests.

## Open Questions
- ⏸️ What is `mta_domain` under Email Routing (no HELO or rDNS)? Candidates: DKIM `d=`, SPF `smtp.mailfrom` domain. Shared with [challenge-flow](../challenge-flow/README.md).
- ✅ B = 0.0001 USD (100 µUSD), paid in a cheap coin (owner, Round 2). Settled through [pay-worker](../pay-worker/README.md)'s first rail.

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-12.** The `price=` in a 402 is the total of the messages that quote covers (the quoted set), not a running total. A hold whose quote would exceed the direct-payment cap is rejected generically.
- **R6-25.** Settlement gas on mainnet likely exceeds sub-cent prices; who pays it at volume, and whether a price floor near settlement cost is needed, is an H5 question.

