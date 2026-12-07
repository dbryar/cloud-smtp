# receiver-policy

**Level**: 🛣️ Highway · **Complexity**: 🟨 Moderate · **Status**: 🟠 Evolving (Round 10b: verification moved to the payment request) · **Phase**: 10
**Last Updated**: 2026-12-07

## TL;DR

A receiving domain publishes one DNS record next to its MX, `_econfri-pay.<domain>`. The record says:
- that the domain may challenge;
- where it is paid;
- how its price is set (`flat` or reputation-based, from `base`);
- the most a challenge can cost (`max`), which is binding;
- which keys sign its payment requests.

Verification happens at payment time, PKCE-style:
1. **The challenge in the SMTP reply** carries only `c=`, the SHA-256 of a random code verifier that the receiver keeps.
2. **The 402 response** (x402 `extra.econfriRequest`, and on the direct page) carries a signed payment request, a JWS with EdDSA. It covers:
   - the recipient domain, sender and recipient;
   - the token and the code verifier;
   - each message's Message-ID hash and price;
   - the amount, network and payee;
   - the expiry.
3. **The payer's wallet or sending service checks it**, before it signs a transfer:
   1. the signature, against the key in DNS;
   2. SHA-256(verifier) against the `c=` in its own reply or DSN;
   3. the token and Message-IDs, against mail it sent;
   4. the transfer it's asked to sign, which must have the signed payee and amount, matching DNS and within `max`;
   5. the expiry.

Draft: section 5.1 (`c=`), section 6.4 (the record), section 6.5 (the signed request and the checks), section 11.6 (e) and (h), section 11.7, section 12.4, and example A.4.

## Origin

The idea came from an outside review of the -00 draft by an email practitioner, a co-founder of a mail platform, on 2026-12-07. It grew into this concept through two owner decisions:
- **The reviewer:** a public way to be contacted, with a price set for people outside your network.
- **The owner:** the payment page offers a contact. The challenge is signed like a JWT over to, from and subject, verifiable against a published key that only the receiving MTA holds.
- **The owner:** a DNS lookup says where to send mail, and what the ECONFRI cost is capped at or based on.

## Design decisions

| Decision | Chosen | Rejected, and why |
|---|---|---|
| Where it's verified | **At the payment request**, by the payer's wallet or sending service (owner, round 10b). | **A signature in the SMTP reply** (round 10a). It doesn't help at the point of payment, which is where a forged page attacks, and it made the reply 150 octets longer. |
| Binding the request to the SMTP transaction | **A PKCE code challenge** (RFC 7636) in the reply, and the code verifier in the signed request (owner). Only the reply's author can produce a matching verifier, and only the sender's side has seen the reply. | The token alone: anyone who knows the sender, recipient and MTA can compute it. |
| Who checks | **The wallet or the sending service.** | **The page.** A forged page can show its own "verified" mark. A person with an ordinary wallet can't check, so direct payment stays transitional. |
| Claims | **A JWS (EdDSA) in the 402**, with no size limit there. Messages are identified by their Message-ID hash. | **The subject.** Gateways rewrite subjects, and it leaks content. |
| Recipient binding | **The key in DNS under the recipient domain**, with `iss` = the domain of `rcpt`. | — |
| Key location | **DNS `<sel>._econfri-pay.<domain>`**, the same record format as sender keys. JWKS at `pay.<domain>/.well-known/econfri/jwks.json` is allowed, and DNS wins if both exist. | **JWKS on the apex.** The apex web server is often run by someone else. |
| Key namespace | **Separate from `_econfri.`** | A receiver key must never verify as a sending-service payment key, and the reverse. |
| Proxied clone page | **Check (4):** the transfer must match the signed `payTo` and `amt`. | — |
| Downgrade | **`s=` lists the active selectors.** When present, unsigned requests are refused. A DNS failure with a cached `s=` fails closed for 30 days. | — |
| `max` | **Binding.** The receiver rejects without a challenge rather than exceed it, and the payer refuses anything above it. It is at most ECONFRI-MAX-PRICE (1 USD). | — |
| `basis` and `base` | **Informative,** except that `flat` caps each message at `base`. | Publishing thresholds or the curve invites senders to game the score. |
| Contact on the page | **SHOULD show the postmaster address.** It's a usability feature only. | — |

## What it buys and what it doesn't

- **Defeats a clone page, a rewritten link and a forged bounce.** A clone page that proxies the genuine request fails check 4 when it swaps the payee. A link rewritten by a gateway is harmless. A forged bounce with its own page fails check 1.
- **Gives the payer a quote signed by the receiver.** It's evidence in a refund or toll dispute.
- **Tells a sender before it sends** whether a domain may challenge and its worst-case cost. This stands in for the EHLO keyword on hosted MXs.
- **Doesn't help a person whose wallet doesn't check.** For them the protection is still the wallet-only rule, no payment requests by email, and the URI on the recipient's domain. Wallet support is a standards and adoption question, not something this repo can do on its own.

## Build (phase 10, after phase 9 or alongside it)

1. **core.**
   - Code verifier and challenge generation.
   - A JWS signer and verifier (EdDSA; Ed25519 is already a dependency).
   - The claim set.
   - The five checks.
   - A parser for the receiver policy record.
   - Tests: vectors for each check, and refusal of a request whose payee, amount, `cv` or Message-ID was changed.
2. **filter.**
   - Generate the verifier and store it in the Token DO with the hold.
   - Add `c=` to the reply.
   - Enforce `max` before holding.
3. **pay.**
   - Sign the request with the Wrangler secret `REQUEST_SIGNING_KEY` (selector from config) and put it in `extra.econfriRequest`.
   - Show the postmaster contact on the page.
4. **econfri-agent.**
   - Look up `_econfri-pay`, make the five checks, and refuse a request that fails any.
   - Cache `s=` for 30 days.
5. **DNS.** Publish the records on the test zones, with `t=y` first. **Needs the owner's say-so.**

## Validation

- **V1:** `c=` survives Cloudflare's `setReject`, and reaches the transcript and DSN from Gmail, Postfix and M365 behind Proofpoint.
- **V2:** the agent refuses:
  - a proxied request with a swapped payee;
  - a request whose `cv` doesn't match the reply;
  - a request for a Message-ID it didn't send;
  - an unsigned request from an `s=` domain.
- **V3:** a challenge above the published `max` is never issued (filter) and never paid (agent).

## Open questions

- ⏸️ Should `max` also be per message, or only per quote? The draft says per quote for now, which matches ECONFRI-MAX-PRICE.
- ⏸️ Should the record carry the reviewer's "price to be contactable", meaning a sender could pay before sending, with no challenge? It needs a token before a message exists. It's deferred to after the shadow data.
