# challenge-flow: abuse model

**Round 3, 2026-12-06.** The owner asked for the [abuse analysis](abuse.md) to be modelled, including backscatter when a scammer uses legitimate infrastructure to bulk-send as *your* domain. The goal is that ECONFRI introduces **no new attack vector**. A bounce may still carry a pay link, but it should only become a real payment through a deliberate user action guided by the sender's own mail service.

Model: [`model/abuse_model.py`](model/abuse_model.py) (Python standard library; `python3 abuse_model.py`). Full output: [`model/results.md`](model/results.md).

## Method

Each scenario is 1,000,000 attack messages. For each one the model estimates the harm **today** (no ECONFRI, with the same attacker using what already exists) and **with ECONFRI** under five cumulative policies. The headline metric is **excess card captures**: people who type payment details into an attacker's page, over and above today. The micropayment amounts don't matter to a scammer. What a "pay to deliver" lure is worth is the card number it harvests.

Every parameter is a triangular range (low, mode, high). The model draws 20,000 times and reports the median with the 5th–95th percentile.

### Scenarios

```mermaid
flowchart LR
    subgraph Forged
        A[A. Forged notice<br/>sent by the scammer]
    end
    subgraph Toll[Toll receiver: scammer's own domain challenges everyone]
        B[B. Real people write to it<br/>their own provider bounces]
        C[C. Scammer spoofs YOUR domain to it<br/>through shared SPF infrastructure<br/>the relay bounces to your users]
    end
    subgraph Honest[Honest ECONFRI receivers]
        D[D. Scammer spoofs YOUR domain to them<br/>genuine 402 bounces reach your users]
        E[E. Spoofs draw complaints<br/>YOUR domain's reputation falls<br/>your real mail gets challenged]
    end
```

- **A. Forged notice.** "Your email to Big Bank was rejected; pay here." It needs no ECONFRI; what ECONFRI can add is believability.
- **B. Toll receiver, organic.** A domain the scammer runs (or has hijacked) challenges every sender at about score 25. Real people write to it, and their own providers send them genuine bounces carrying its link. Today the same operator can already put a URL in its reject text; ECONFRI could make paying there the *expected* step.
- **C. Toll receiver plus spoofed backscatter.** The scammer sends as your domain's addresses through shared infrastructure your SPF allows. [BreakSPF (NDSS 2024)](https://www.ndss-symposium.org/ndss-paper/breakspf-how-shared-infrastructures-magnify-spf-vulnerabilities-across-the-internet) found 23,916 such domains, 23 of them in the top 1,000. The mail goes to the toll domain, and the relay's genuine bounces land in your users' mailboxes. A malicious receiver ignores receiver-side rules.
- **D. Honest receivers abused.** The same spoof, sent to honest ECONFRI domains, makes them send genuine 402 bounces to your users. Those are payment requests to bystanders from innocent parties.
- **E. Reputation poisoning.** Spoofed spam draws complaints. Two complaints take a domain from 50 to 0 at that receiver. Below 20 there's no upward drift, so your real users' first contacts there start being challenged, and they stay challenged.

### Policies (cumulative)

| | Adds |
|---|---|
| **P0** | As built before this round: 402 on SPF pass; the phase 5 pay page would take payment from whoever opens the link |
| **P1** | Issuing a 402 needs DKIM aligned with the MAIL FROM organization, and reputation is attributed to a domain only with that domain's DKIM. Receiver-side; **built** |
| **P2** | The pay page never takes payment from a visitor; it explains and points to the sender's provider |
| **P3** | **The sending provider's own interface is the only place to pay.** The provider shows the request, matches it to a message the user sent, and pays with a signed request after the user confirms. A link in a bounce is never the path |
| **P4** | Providers suppress challenges in backscatter (no matching sent message) and suppress domains detected as toll receivers |

### Parameters

| Parameter | Range (low / mode / high) | Basis |
|---|---|---|
| Clicks on a forged bounce lure | 2% / 5.4% / 10% | [Fortra 2025](https://www.fortra.com/resources/guides/2025-phishing-simulation-benchmark-report): 5.42% click across 14 M recipients |
| Card entry after a phishing click | 20% / 37% / 50% | Fortra: 1.99% submit ÷ 5.42% click |
| Card entry when paying on the page is the *expected* step | 60% / 80% / 95% | Assumption: it's the intended action, so conversion is a checkout rate, not a phishing rate |
| Clicks on a URL in a bounce today | 0.5% / 2% / 5% | Assumption: nobody expects a pay link in a bounce today |
| Clicks on a link in your own bounce once pay links are normal | 10% / 25% / 50% | Assumption: the bounce is genuine, about mail you sent, and the link is "how you fix it" |
| Clicks on a link in a bounce for mail you didn't send | 1% / 3% / 8% | Assumption |
| Normalization uplift on forged lures | +20% / +100% / +200% | Assumption; the toll-text wave shows how far routine-looking small payments go ([IC3](https://www.ic3.gov/PSA/2024/PSA240412)) |
| Residual bounce-link habit under P3 | 0% / 10% / 30% | Assumption: non-aware providers still show links, and habits linger |
| Inbox delivery: forged / own bounce / backscatter | 5–40% / 85–99% / 30–90% | Assumption |
| Toll challenges shown before providers suppress the domain (P4) | 5% / 20% / 60% | Assumption |
| Backscatter challenges still shown (P4) | 5% / 20% / 50% | Assumption |
| Honest receivers challenging a spoof (needs a poisoned domain) | 5% / 30% / 60% | Assumption; a new authenticated spoof scores 54–62.5 and isn't challenged until the domain is poisoned |
| Value of a captured card to the scammer | $50 / $150 / $400 | Assumption |
| Complaints per delivered spoof; spoofs per receiver; spoofs using real addresses | 0.05–1%; 20–500; 30–100% | Assumption |

The assumptions are deliberately wide. The conclusions below hold across the 5th–95th range, not only at the median.

## Results

Excess card captures per 1,000,000 attack messages, median (5th–95th):

| Policy | A forged | B toll, organic | C toll + your-domain spoof | All scenarios | Value to scammers |
|---|---|---|---|---|---|
| P0 | 3,758 | 191,974 | 12,253 | **210,079** (118,824–329,952) | $39 M ($16 M–$84 M) |
| P1 | 3,758 | 191,974 | 12,253 | 210,079 | $39 M |
| P2 | 0 | 81,883 | 2,782 | 85,204 (42,053–147,837) | $16 M |
| P3 | 0 | 9,989 | 300 | **10,128** (2,214–25,935) | $1.8 M |
| P4 | 0 | −2,823 | −3,607 | **−6,373** (−16,182–1,603) | −$1.1 M |

Payment requests reaching bystanders, and reputation poisoning:

| Policy | D: genuine 402 bounces to your users from honest receivers | E: your real first contacts challenged at a spoofed-to receiver |
|---|---|---|
| P0 | 181,786 (73,968–333,559) | 10.3% (0.8%–46.7%) |
| P1 and later | **0** | **0%** |

In scenario C, the toll domain's bounces reach your users in the same numbers as today (about 600,000). A malicious server can already reject with any text. P4 cuts that to about 140,000, below today's level.

## Conclusions

1. **As built and as planned for phase 5 (P0), ECONFRI would be a new attack vector.** The damage is about 210,000 extra card captures per million attack messages, almost all from toll receivers (B). Once "pay on the page from your bounce" is the normal way to deliver mail, a scammer only has to run a domain people write to. Their own providers' genuine bounces then carry its checkout page, and people use it as intended.
2. **Receiver-side rules (P1) protect your domain from spoofing, and nothing more.** They eliminate honest-receiver backscatter (D) and reputation poisoning (E) completely. They can't touch toll receivers, because a malicious receiver ignores them.
3. **A pay page that takes no payment (P2) isn't enough.** It removes the uplift on forged notices (A). But while the bounce link is how you pay, clicking bounce links becomes normal, and the toll domain's own page is one form away (B: 82,000).
4. **Payment through the sending provider's own interface (P3) is what removes the new vector.** This is the owner's "legitimate user action guided by their sending service". The excess falls to about 10,000. All of it comes from the residual-habit assumption: people who keep clicking bounce links even though they never need to. At 0% residual habit it's zero.
5. **Provider hygiene (P4) takes it below today**, because suppressing toll domains and backscatter also blocks today's reject-text lures.
6. **The money a toll receiver can collect *legitimately* is small and bounded.** Under P2–P4, payments it collects through providers come to about $1,000–$4,000 per million messages at a score-25 price, capped by the $1 ceiling and payer budgets. The harm that matters is card capture, and P3 removes it.

## Decisions taken from the model

- **Built:** P1. A 402 needs SPF pass and DKIM from the MAIL FROM organization (`Identity::return_path_signed`). Reputation is credited or charged to a domain and its addresses only with the domain's DKIM. Unsigned mail is keyed `address#network` and to the network (`Identity::keys`). Live on the filter as of version `084a38e7`.
- **In the draft:**
  - 4.4: domain attribution needs DKIM.
  - 6.2: the pay endpoint never takes payment from a person; a POST must be signed by the sending service for the token's MTA domain, with a key in DNS (e.g. RFC 9421, `_econfri`).
  - 10.1: a human can follow the link to learn why, but pays only through an aware sender.
  - 11.6 (c): SPF plus aligned DKIM.
  - 11.7: confirmation happens in the provider's own interface.
  - 11.8: summarises the model.
- **Transition (owner, Round 3): keep the payable link in the bounce for the early days.** "A legitimate user will, in the early days, possibly see a 'you need to pay' and a URL … they may go and use that URL to get their email through. In a future where ECONFRI is mainstream, the sending server must support the NDR and match it against a legitimate sent email before presenting a payment message to the user."
  - The switch is **per sending service**. A token is payable directly from the link until its MTA domain publishes an ECONFRI payment key. From then on, only that service can pay (signed), after matching the bounce to mail it sent and getting its user's confirmation.
  - The direct page shows enough for the sender to recognize their own message, and payment is x402 from the person's own wallet only, with no cards (see Deployment path).
  - Draft 6.2.1 and 6.2.2; pay-worker phase 5.

## Deployment path (a plan, not a forecast)

Adoption can't be modelled, so the transition can't be judged by forecasting how fast receivers and sending services adopt. What the model *does* show is the mechanism. The extra harm comes from two things, whatever the adoption speed:

1. **A genuine flow that teaches people to enter payment details on a page they reached from a bounce.** That is what makes a toll domain's page (B, C) or a forged notice (A) convert like a checkout.
2. **Bounces that nobody checks against sent mail.** Backscatter and forged notices look as payable as real ones.

So the path is built to make both impossible at every stage, rather than hoping adoption runs in the right order.

```mermaid
flowchart LR
    S0[Stage 0: pilots<br/>direct payment by wallet hand-off only<br/>receiver rules on] --> S1[Stage 1: sender side built<br/>key, matching, own-UI payment<br/>in at least one open MTA or provider]
    S1 --> S2[Stage 2: wider receiver deployment<br/>each sending service switches<br/>when it publishes its key]
    S2 --> S3[Stage 3: standards track<br/>direct payment removed]
```

- **Stage 0, pilots (now).** Receivers like cloud-smtp put the payable link in the bounce, as in the phase 1–2 tests. All receiver-side rules apply: SPF plus aligned DKIM before a 402, DKIM before domain reputation, the $1 ceiling, the link on the recipient's domain. **Payment is x402 from a supported wallet only, with no cards and no exceptions** (owner, Round 3). The wallet shows the payee and the amount and applies its own limits. A genuine ECONFRI flow therefore *never* asks anyone to type a card number into a page, at any stage, so every page that does is fake. This removes mechanism 1 for card harvesting during the transition, not just after it. People without a wallet can't pay; the owner accepts that.
- **Stage 1, sender side before wide receiver rollout.** Build and publish the sending-service side (payment key, matching each bounce to sent mail, payment in the service's own interface) in at least one open-source MTA or mail provider. Do this *before* promoting ECONFRI for wide receiver deployment. Receivers alone shouldn't be pushed ahead of any sender-side support.
- **Stage 2, wider deployment.** Each sending service switches its users to matched payment when it publishes its key (draft 6.2.1). This is a per-service switch, not a global date.
- **Stage 3, standards track.** Direct payment (draft 6.2.2) belongs to the Experimental draft only. The draft says a later revision is expected to remove it.

**Tripwires.** These are signals to watch, not forecasts. Each one should speed up the move to Stage 3:
- ECONFRI-themed lures reported in the wild (forged "pay to deliver" notices, fake pay pages). Response: reference implementations stop offering direct payment, and guidance goes out.
- A receiving domain challenging authenticated first contacts at volume, which looks like a toll receiver. Response: providers suppress it, and operators report it.
- Direct payments to a domain far beyond its normal inbound volume.

**What people are told, at every stage:** ECONFRI never emails you a bill. You only ever pay for a message *you* sent, never more than $1, and only from your own crypto wallet or your own mail provider. ECONFRI never takes cards, so a page asking for a card number is always fake.

## Limits

- Most parameters are assumptions; only click and submit rates come from published benchmarks. Validating them needs measurement: how providers render a 402 in their bounces, how people react, and whether toll domains can be detected. That is the second half of the scale spike.
- The model doesn't forecast adoption. Its tables assume the worst case for the direct-payment policies (paying from a bounce link is fully habitual). That bounds the risk the deployment path has to remove; it doesn't predict when it would arise.
- The model treats scenarios independently and ignores attacker adaptation (for example, a toll domain that challenges only some senders to avoid detection under P4). Adaptation weakens P4 more than P3: P3 doesn't rely on detection.
- Negative excess under P4 assumes providers would apply the same suppression to today's lures, which they could do with or without ECONFRI.
