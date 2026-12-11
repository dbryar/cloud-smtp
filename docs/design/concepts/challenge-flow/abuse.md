# challenge-flow: abuse from the other side

**Round 3, 2026-12-06.** Modelled in [abuse-model.md](abuse-model.md): payment only through the sending provider's own interface is what keeps ECONFRI from being a new attack vector, and DKIM alignment protects a spoofed domain.

 The owner asked how a bad actor could exploit ECONFRI itself: forge payment requests to get money out of people who never owed it. For example: *"Your email to Big Bank was rejected. Payment required to deliver: pay here."*

## Why this matters more than it first looks

The lure already exists without ECONFRI, and it works:

- **Small-amount payment scams.** The FBI's IC3 warned in April 2024 about texts claiming unpaid road tolls ([I-041224-PSA](https://www.ic3.gov/PSA/2024/PSA240412)). The sample asked for $12.51, an amount small enough to feel routine. Over 2,000 complaints came in within about a month. [Later reporting](https://www.techradar.com/pro/security/you-havent-actually-got-a-massive-road-toll-bill-its-a-phishing-scam-fbi-warns) puts it at more than 60,000 complaints in 2024 and over 10,000 domains used for fake payment pages.
- **Fake bounces.** "Undelivered mail" and "delivery failure" notices are a staple phishing lure. People read bounces quickly because one normally means something went wrong ([PCRisk](https://www.pcrisk.com/removal-guides/34162-undelivered-mail-returned-to-sender-email-scam), [MailChannels](https://blog.mailchannels.com/?p=740)).
- **402 responses against automated payers.** x402 clients that sign payments automatically have been drained by hostile servers naming their own price. One advisory describes a server taking a small payment, learning the wallet, then asking for the whole balance ([CSA research note](https://labs.cloudsecurityalliance.org/wp-content/uploads/2026/10/CSA_research_note_x402_agent_payment_sdk_flaws_20261025-csa-styled.pdf); see also [Five Attacks on x402](https://arxiv.org/abs/2605.11781)).

ECONFRI combines the three: a bounce, a micropayment and a 402. The risk isn't that ECONFRI opens a new channel for fraud. It's that **it makes "pay a small amount to get your email delivered" look normal**, and normal is what phishing relies on. If genuine ECONFRI requests ever look like an email with a pay link, every forged one gains credibility.

## Threats

| # | Attack | Target | Needs ECONFRI deployed? |
|---|---|---|---|
| T1 | **Forged rejection notice**: "Your email to Big Bank was rejected; pay $0.40 to deliver", sent to anyone | People who send email | No, but ECONFRI makes it believable |
| T2 | **Forged "held mail" notice**: "A message for you is held pending a delivery fee" | People who receive email | No, same |
| T3 | **Backscatter**: send to an ECONFRI domain with a forged return path, so the *real* 402 bounce reaches a bystander | Bystanders | Yes |
| T4 | **Toll domain**: run a receiving domain that challenges everyone at the maximum price, then get people or systems to write to it (sign-ups, "reply to claim", auto-replies, list confirmations) | Senders with automatic payment | Yes |
| T5 | **Price escalation** against an automatic payer: quote a much higher price than the curve allows, or many challenges in a row | Payer wallets | Yes |
| T6 | **Lookalike pay endpoint**: a copy of a real 402 notice, with the token format intact but the link on a lookalike domain | People who send email | Partly |
| T7 | **Paying for the spammer**: get a victim to pay a token for the attacker's own blocked message ("unlock your pending email"), so the victim funds the spam | Anyone | Yes |
| T8 | **Bounce amplification by a toll receiver** (raised by the owner): a domain configured, maliciously or after a takeover, so every sender scores around 25. Every message to it produces a *genuine*, authenticated bounce from the sender's own provider, with a pay link that passes the same-domain check. Drive volume with a published support address, a sign-up flow or a compromised popular domain. Each payment is small, but it's mass solicitation delivered by legitimate mail systems, and a flood of bounces for the providers | Senders, and their providers | Yes |

## Mitigations

### Built (phase 3)

- **M1. A receiver never sends a payment request by email.** The pay-link reply (option D) is gone. The 402 lives only in the SMTP reply to the sending server, which is the sender's own provider. Any *message* asking for an ECONFRI payment is therefore forged. Owner: "if the service doesn't handle it, that's on the service provider." Counters T1 and T2 by giving people one rule they can rely on.
- **M2. Challenges go only to authenticated envelope senders.** A 402 needs SPF pass *and* a DKIM signature from the MAIL FROM organization; otherwise the message gets the generic reject, with no price and no link (`RejectReason::Unauthenticated`). SPF alone isn't enough, because shared infrastructure can pass it for any domain that authorizes it (BreakSPF). Counters T3 and the spoofed backscatter in model scenario D. Reputation is attributed to a domain only with its DKIM, which counters model scenario E.
- **M3. The pay link is on the recipient's own domain** (`pay.<recipient domain>`). The token is bound to (sending system, sender, recipient). This partly counters T6: a link on any other domain is fake. **Owner decision (2026-12-06): keep the link in the reject text, same domain only**, so people can pay before providers support ECONFRI. This is draft 6.1 and 11.6 (d).

### In the draft (Sections 6.1, 7.4, 11.6–11.8)

- **M4. Recipients never pay.** "A receiving MTA MUST NOT ask a recipient to pay for mail addressed to them." Any message saying otherwise is fraud. Counters T2.
- **M5. Payment endpoints are bound to the recipient domain.** The challenge URI's host MUST be the recipient's domain or one of its subdomains. A payer MUST check this against the recipient of the message *it* sent. Counters T6. A DNS-published endpoint (`_econfri.<domain>` TXT) is a possible extension.
- **M6. Pay only for your own message.** The token is `sha256(sending system | sender | recipient)`, so a sending MTA can **recompute it** from a message in its own queue and check that the challenge matches. A payer MUST NOT pay a token it can't match to mail it sent, and MUST NOT act on a challenge found in the content of inbound mail. This needs no cryptography. Counters T7 and T1.
- **M7. A price ceiling in the protocol.** The cost curve already tops out at about $1 (score 0). Make it normative: a challenge above the ceiling is invalid, and payers MUST refuse it. A notice asking for $49.99 is fake by definition. Counters T5, and T1's larger amounts.
- **M8. Payer policy.** Automatic payers SHOULD have per-domain and daily budgets. They MUST NOT pay automatically for mail a third party can trigger: auto-replies, confirmations, bounces and list traffic. Other `auto-generated` mail, such as an agent's own messages, may be paid only within a spending mandate its owner sets (per-message and per-period limits), and a person MUST approve the first payment to any new recipient domain. They SHOULD ask a person before paying a domain for the first time in every other case. A reply, or mail to an established correspondent, is never paid: a challenge on one is evidence of a toll domain (see M10). Counters T4 and T5. A toll domain can only take what payers' policies allow, and only up to the ceiling.
- **M9. Providers present challenges in their own interface.** An ECONFRI-aware provider shows "Pay 0.0004 USD to deliver to alice@example.com?" in its own UI, paying from the user's account with M5–M8 applied. It never shows a bare link in a bounce.
- **M10. Replies are never charged.** A receiver MUST NOT challenge a DKIM-authenticated sender its recipient has written to or replied to (established correspondence, draft §4.6). The receiver learns of correspondents from its own mail store: in cloud-smtp, the `contacted` and `replied` feedback outcomes record the pair. A payer never pays a challenge on a reply, and counts it against the challenging domain. Counters T4: a toll domain can't charge for a conversation its own user started.

### Open

- **Signed challenges.** A DKIM-style signature over (token, price, recipient domain, expiry), with the key in DNS, so a quoted challenge can be verified offline. M6 covers the sender's own MTA; a signature would also cover a person pasting a bounce into a wallet. Deferred: M5 plus M6 may be enough.
- **T8 mitigations (draft 11.8, not yet proven).**
  - The ceiling bounds the loss per message, and payer budgets bound it per user.
  - Honest receivers SHOULD NOT challenge a DMARC-passing sender with no negative history. That gives providers a testable signal: authenticated first contacts being challenged means a toll receiver. Our filter already meets this, because a new DMARC-pass sender scores 62.5. Only per-message evidence, such as a phishing finding, can push one into the band.
  - Providers track each receiving domain's challenge rate and stop showing anomalous ones.
  - Operators alert on their own challenge-rate spikes. **Not built yet:** the filter should emit a challenge-rate metric.
- **Spike: unintended consequences at scale** (owner, 2026-12-06). Before ECONFRI is pushed as a standard, study what happens if it becomes mainstream:
  - T8 in volume: bounce load on providers, and how much a toll domain could collect under realistic payer policies.
  - How the major providers render a `555`/`450` reason containing a link in their bounces.
  - Whether the "no challenge for an authenticated first contact" signal is enough to spot toll receivers.
  - Whether wide use of small payments trains people to pay.
  - What a compromised operator config could do in an hour before alerts fire.

  Method to be set: modelling first, then a measured test with several providers.

## Residual risk

T1 and T2 need no ECONFRI at all; fake bounces already exist. What the design controls is whether a genuine request can be mistaken for a forged one. With M1 and M4, the rule for people is short: **ECONFRI never emails you a bill, and never asks you to pay to receive mail.** That works the same way as a bank's "we will never send you a link to log in".
