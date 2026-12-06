# scoring-core

**Level**: 🏘️ Neighborhood · **Complexity**: 🟨 Moderate · **Status**: 🟡 Stable (Round 3) · **Phase**: 2
**Last Updated**: 2026-12-06

## TL;DR

`crates/core` is pure Rust with no I/O, tested natively. It turns what the filter knows about a message into **one trust score (0–100) that drives the 402 gate**. Reputation dynamics, identity, the trust scorer, recipient rules and phishing checks all live here. The filter (phase 3) does the lookups and writes. The old Go code (`git show 52a8260:legacy/go/internal/reputation/dynamics.go` and its neighbours) is a reference for behaviour, not a contract.

## Owner decisions (Round 3, 2026-12-06)

1. **One score.** The five-signal trust score is the gate score. Stored reputation feeds it as signals. The Go code gated on reputation alone and used the trust score only for rules. Consequence: first contact is free **for authenticated senders**. The whitepaper, concept and README say so.
2. **Complaints are capped and counted once per recipient.** A complaint from a person (`user_spam`, `user_blocked`) takes at most 25 points. A repeat from the same recipient about the same sender changes nothing. Pipeline outcomes (`filtered`, `rule_blocked`) are not capped. Weighting complaints by the complainer's own history is a later refinement.

## Modules

| Module | What it does |
|---|---|
| `reputation` | `delta`/`apply` for outcomes: linear gain (+1 delivered, +2 read, +3 replied, +5 allowlisted); convex loss `base · e^(2(1 − s/100))` with bases 5 rule, 10 filtered, 20 spam report, 50 block; complaint cap and dedupe. `decay`: 90-day half-life toward 50, none at or below 20. All in `DynamicsConfig` |
| `identity` | Reputation keys from the envelope and Cloudflare's auth results. Sending system = organizational domain of DKIM `d=` if DKIM passed, else of the SPF mail-from if SPF passed. Sender domain from DMARC `header.from`, else the envelope. Organizational domains come from the Public Suffix List (`psl`), replacing Go's hard-coded list of 11 suffixes. IPv6 is keyed by its /64 |
| `trust` | Weighted signals: IP 0.20, domain 0.25 (composite score first, then domain), auth 0.25 (SPF 33 + DKIM 33 + DMARC 34), sender 0.20, user 0.10. A recipient's block or allow forces 0 or 100. Spamhaus: DROP forces 0; SBL/XBL/CSS zero the IP signal and DBL zeroes the domain signal, and either caps the total at 45 (always pays); PBL/AuthBL cap the IP signal at 30; a DBL "abused legit" listing caps the domain signal at 30 |
| `rules` | `rules` rows: `from_contains`, `domain_equals`, `subject_contains`, **`header_contains`** (now evaluated: `"Name: text"` or `"Name"`), `score_below`/`score_above`, AND or OR. Highest priority wins; at equal priority the recipient's own rule beats a global one. Unknown trigger fields are an error, not a silent skip |
| `phishing` | Findings that each subtract points (none blocks alone): display-name spoof (15), lookalike domain by edit distance ≤ 2 or same name on another suffix (25), punycode or mixed-script domain (15), Reply-To to another organization from an unknown sender (10), link text vs target mismatch (15), DMARC fail where the policy is quarantine or reject (25), risky attachment types (15). `protected` = the recipient's domains plus operator-listed brands |
| `gate` | `decide(score)`: accept at 50+, challenge with `price()` from the reject floor (5) up to 50, reject below 5 |

New-sender trust scores with no history: SPF + DKIM + DMARC pass → 62.5 (free); SPF + DKIM, DMARC fail → 54 (free); SPF only → 45.75 ($0.0002); neither → refused by Cloudflare before the Worker runs.

## Open
- Where a sender's own score updates happen (feedback consumer, phase 3), and how `repeat_complaint` is looked up (`feedback_events` by sender and recipient).
- DKIM key fingerprint as the strongest identity needs a DNS lookup over HTTPS; deferred.
- Protected brand list: where operators set it (`config:v1` or `DIR_DB`).
- Wasm size: the filter grew from 212 to 567 KiB gzipped with `psl` and `idna`. Fine for now (limit 3 MB free, 10 MB paid).

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-10.** Complaints count as a rate over volume from the complaining recipient's domain, deduplicated per recipient per domain key, weighted by the complainer's tenure; one recipient domain can move a sender's score by a bounded amount. Lands with the complaint source (storage project).
- **R6-11.** Owner decision (2026-12-07): paid release is neutral (`delivered_paid`, no reward) but attributable; an unpaid expired hold is a small penalty once per token. Not paying therefore lowers the score; paying doesn't raise it.
- **R6-13.** An SPF-only first contact scores in the challenge band, and because a 402 needs DKIM from the MAIL FROM organization, it gets the generic reject, not a price. This is the Round 3 DKIM rule working as intended; the whitepaper and draft are aligned to it.
- **R6-19.** Identity uses the passing DKIM signature aligned with the MAIL FROM organization, not the first one listed.

