# scoring-core

**Level**: 🏘️ Neighborhood · **Complexity**: 🟨 Moderate · **Status**: 🟡 Stable (Round 1) · **Phase**: 2
**Last Updated**: 2026-12-04

## TL;DR

`crates/core` is pure Rust with no I/O, tested natively. It holds reputation (sender, domain, IP, composite), asymmetric dynamics, lazy decay, the five-signal trust scorer, the rule engine, and new phishing rules. The old Go code in `legacy/go/internal/{reputation,trust}` (removed; read it with `git show 52a8260:legacy/go/internal/reputation/dynamics.go` and similar) is a **reference for behaviour, not a contract**: no requirement to match it test for test.

## Carried over (from the Go design, now intent rather than parity)
- Asymmetric dynamics: linear gain, convex loss.
- Lazy decay: 90-day half-life, no upward decay at or below 20.
- Trust levels: verified 80+, trusted 60+, neutral 40+, suspicious 20+, blocked under 20. A blocked user is forced to 0, an allowed user to 100.
- Weights: ip 0.20, domain 0.25, auth 0.25, sender history 0.20, user override 0.10 (from KV `config:v1`).
- Identity bound to the DKIM key fingerprint first, then domain, then address, then IP.

## Changes
- Rule `header_contains` is now evaluated. Go parsed it but never evaluated it.
- Rule actions `allow | block | quarantine | tag | flag` get a defined effect; see the source doc's rule actions table. Under delivery-forward, `tag` and `flag` become `X-` headers.
- New phishing rules, each a negative signal rather than a block: display-name spoof, lookalike domain (punycode, mixed script, edit distance 1–2), Reply-To mismatch from an unknown sender, link text vs href mismatch, DMARC fail on p=reject/quarantine, risky attachment types.

## Done when (phase 2)
Unit tests cover each behaviour above, using the Go tests as a source of cases where useful.
