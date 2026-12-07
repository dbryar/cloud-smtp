# receiver-policy

**Level**: 🛣️ Highway · **Complexity**: 🟨 Moderate · **Status**: 🟠 Evolving (Round 10, new) · **Phase**: 10
**Last Updated**: 2026-12-07

## TL;DR

A receiving domain publishes one DNS record next to its MX, `_econfri-pay.<domain>`. The record says:
- that the domain may challenge;
- where it is paid;
- how its price is set (`flat` or reputation-based, from `base`);
- the most a challenge can cost (`max`), which is a binding commitment;
- which keys sign its challenges.

The challenge in the SMTP reply gains `exp=… k=<selector> sig=<Ed25519>`. The signature covers the token, a hash of the Message-ID, the price, the expiry and the pay URI. A sender rebuilds those fields from its own copy of the message, as a DKIM verifier does, so the reply doesn't repeat the addresses or the subject.

Draft: section 5.1 (signed fields), section 6.4 (record), section 11.6 (e) and (h), section 11.7, section 12.4, and example A.4.

## Origin

The idea came from an outside review of the -00 draft by an email practitioner, a co-founder of a mail platform, on 2026-12-07. It grew into this concept through two owner decisions:
- **The reviewer:** a public way to be contacted, with a price set for people outside your network.
- **The owner:** the payment page offers a contact. The challenge is signed like a JWT over to, from and subject, verifiable against a published key that only the receiving MTA holds.
- **The owner:** a DNS lookup says where to send mail, and what the ECONFRI cost is capped at or based on.

## Design decisions

| Decision | Chosen | Rejected, and why |
|---|---|---|
| Claims | **Signed, not carried.** The signature covers fields the sender already has. | **A JWT in the reply.** It breaks the 512-octet reply limit, gateways shorten the summary line, and it puts the subject into bounces and URLs. |
| Message binding | **SHA-256 of the Message-ID** (empty at RCPT TO). | **The subject.** Gateways rewrite subjects, and it leaks content. |
| Envelope binding | **Through the token**, which is already SHA-256(mta\|from\|rcpt). | Signing the addresses again adds nothing. |
| Recipient binding | **Through the key's DNS location** under the recipient domain. | — |
| Key location | **DNS `<sel>._econfri-pay.<domain>`**, the same record format as sender keys (draft 6.2.1). Mail admins control DNS. | **`.well-known/jwks` on the apex.** The apex web server is often run by someone else. |
| Key namespace | **Separate from `_econfri.`** | A receiver key must never verify as a sending-service payment key, and the reverse. |
| URI | **Signed.** Software reads the full reply from the SMTP transcript, where gateways leave it intact. | Leaving it unsigned would let a copied signature be paired with a swapped URI and its per-challenge secret. |
| Downgrade | **`s=` lists the active selectors.** When present, unsigned challenges are refused, and a DNS failure with a cached `s=` fails closed for 30 days, as R6-07 does for sender policy. | — |
| `max` | **Binding.** The receiver must reject without a challenge rather than exceed it, and the payer refuses anything above it. It is at most ECONFRI-MAX-PRICE (1 USD). | — |
| `basis` and `base` | **Informative,** except that `flat` caps each message at `base`. | Publishing thresholds or the curve invites senders to game the score. |
| Contact on the page | **SHOULD show the postmaster address.** It's a usability feature only, since a cloned page can copy it. | — |
| `_econfri-pay` name | **Kept.** It was introduced for the payee (R6-09) and now carries the whole receiver policy. | **A new `_econfri-rcpt` name.** It would churn a decision already in the draft. |

## What it buys and what it doesn't

- **It lets software reject a forged challenge without following any link.** That covers sending services, agents, wallets and gateways, and matters because the URI in a bounce can't be trusted once a gateway rewrites it (H3).
- **The payer holds a quote signed by the receiver.** It is evidence in a refund or toll dispute (draft 11.8).
- **A sender knows before sending** whether a domain may challenge and its worst-case cost. This also stands in for the EHLO keyword on hosted MXs like Cloudflare, which can't advertise it.
- **It doesn't help a person reading a bounce.** For them the protection is still the wallet-only rule, no payment requests by email, and the URI on the recipient's domain.
- **It adds little for an agent that builds `pay.<rcpt>` itself and fetches over TLS.**

## Build (phase 10, after phase 9 or alongside it)

1. **core.**
   - `challenge::signing_input()` and `sign()`/`verify()` (Ed25519, already a dependency via httpsig).
   - A parser for the receiver policy record.
   - Tests: the signing-input vectors, a reply under 512 octets with a long URI, and record parsing (unknown tags, `max` above 1 USD clamped, `s=` list).
2. **filter.**
   - Sign challenges with the Wrangler secret `CHALLENGE_SIGNING_KEY`. The selector comes from `config:v1`.
   - Hash the Message-ID.
   - Enforce `max` from config before holding.
3. **pay.**
   - The 402 JSON carries the same `exp`, `k` and `sig`.
   - The page shows the postmaster contact.
4. **econfri-agent.**
   - Look up `_econfri-pay`, verify `sig`, and refuse unsigned challenges when `s=` is present or a price above `max`.
   - Cache `s=` for 30 days.
5. **DNS.** Publish the records on the test zones, with `t=y` first. **Needs the owner's say-so** (no DNS changes without it).

## Validation

- **V1:** does the longer reply survive Cloudflare's `setReject` and the senders already tested (Gmail, Postfix, M365 behind Proofpoint) intact in the transcript? It's the same test as H3, with a longer line.
- **V2:** the agent refuses a forged bounce that copies a genuine `sig` but changes the price, the URI or the Message-ID, and refuses an unsigned challenge from an `s=` domain.
- **V3:** a challenge above the published `max` is never issued (filter) and never paid (agent).

## Open questions

- ⏸️ Should `max` also be per message, or only per quote? The draft says per quote for now, which matches ECONFRI-MAX-PRICE.
- ⏸️ Should the record carry the reviewer's "price to be contactable", meaning a sender could pay before sending, with no challenge? It needs a token before a message exists. It's deferred to after the shadow data.
