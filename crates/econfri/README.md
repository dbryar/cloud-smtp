# econfri-core

The protocol pieces of **ECONFRI** (economic friction), a proposed SMTP extension that lets a receiver ask a sender with poor reputation to pay before a message is delivered. Payment is by wallet over [x402](https://www.x402.org/).

This crate is pure logic with no I/O:

- **`token`**: the payment token bound to a held message, and its lifecycle.
- **`gate`**: the price for a sender's reputation score.
- **`payreq`**: signed payment requests (PKCE `c=` code challenge, JWS over the quote), parsing the `_econfri-pay` receiver policy record, and the five checks a payer makes before paying.
- **`x402`**: x402 v2 payment requirements and payloads.
- **`httpsig`**: RFC 9421 HTTP Message Signatures, for payment by the sending service.

It's used by [cloud-smtp](https://github.com/nexustech-au/cloud-smtp), the reference implementation on Cloudflare Workers. The specification is the Internet-Draft in that repository's `docs/`.

Pre-1.0: a breaking change bumps the minor version.

License: Apache-2.0.
