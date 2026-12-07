# proposal-validation

**Level**: 🛣️ Highway · **Complexity**: 🟧 Complex · **Status**: 🟠 Evolving (Round 5) · **Phases**: 3, 5, 6, 8, 9
**Last Updated**: 2026-12-07

## TL;DR

The ECONFRI proposal makes claims: legitimate mail stays free, the 402 reaches the sender, a sender can pay and the mail then arrives once, payment is cheap enough at this scale, a sending service can pay automatically, and the design adds no new attack vector. This concept turns each claim into a hypothesis with a test and a pass mark, and orders the work so that the slow tests start first. The results feed the Internet-Draft (phase 8) before submission.

## Hypotheses

| # | Claim (whitepaper / draft) | Test | Pass mark | Needs |
|---|---|---|---|---|
| **H1** | Legitimate mail is free: authenticated first contacts score 50+ | Shadow mode on `nexustech.com.au` for 2 weeks; owner labels each message wanted or unwanted | ≥ 95% of wanted mail scores 50+; every wanted message that wouldn't have been delivered is explained | DNS go-ahead (apex MX moves to Email Routing) |
| **H2** | Unwanted mail is challenged or rejected | Same shadow data, plus the Spamhaus and phishing signals | Most unwanted mail scores under 50; reported as a confusion table | H1 data |
| **H3** | The 402 reaches the sender intact and readable | Send from each major provider to `test@opencall-api.com`; record the bounce each one generates: code, reason text, link shown, clickable, truncated | The 402 line with price, token and link survives at every provider tested, or the draft records which ones don't keep it | Accounts at Outlook.com, Yahoo, iCloud, Fastmail, a Microsoft 365 tenant, a Postfix server (Gmail and Postfix done in phase 1) |
| **H4** | A person can pay from the bounce, and the message arrives exactly once | Phase 5 pay Worker on Base Sepolia (testnet USDC, no real money): challenge, pay from a wallet by x402, held copy released; then resend, and check the duplicate is suppressed | Released within 1 minute of payment; arrives once; resend deduplicated by Message-ID | Phase 5 build; a testnet wallet |
| **H5** | Paying is cheap at microtransaction scale | x402 facilitator on testnet, then one mainnet payment of 0.0001 USDC | The facilitator accepts a 100-unit payment; fee and latency recorded. If the fee is more than the payment, record it: the barrier is willingness to pay, not revenue | Phase 5; a small mainnet balance for one test |
| **H6** | A sending service can pay automatically for mail it sent, and only that mail | Reference sending agent: sends through a real MTA, parses the 402, recomputes the token from its own message, pays by x402 with a signed request (key in DNS), resends | It pays only when the token matches its own message, refuses a forged 402 and backscatter, and the receiver refuses unsigned payment for its MTA domain | Phase 5; draft 6.2.1 key format settled |
| **H7** | Spoofing a domain through shared SPF infrastructure gets no 402 and doesn't touch the domain's reputation | Send as an SPF-authorized domain from a server that can't DKIM-sign for it (the legacy server, with a test domain whose SPF includes it) | Generic reject or delivery, never a 402; no `domain_scores` row for the spoofed domain; reputation keyed `address#network` | A test domain whose SPF includes the legacy server; no DNS changes on live domains |
| **H8** | Bad actors fall and stay down (score trajectory, whitepaper 3.6) | Replay shadow-period outcomes through the feedback consumer; inject complaints for known spam | Matches the published trajectory table; complaints capped and deduplicated as specified | H1 data |
| **H9** | Enforcement loses no real mail | Phase 6: `nexustech.com.au` to enforce after H1/H2 review | 2 weeks, no wanted message lost (every reject or challenge of wanted mail is recoverable and explained) | H1 passed |

## Progress

| # | State | Result |
|---|---|---|
| H1, H2 | ⏳ Running | Shadow period started 2026-12-06 on `nexustech.com.au` (ends 2026-12-20). First message: Gmail, would-be `deliver`, score 64.4, recorded with source `shadow` |
| H3 | ⏳ 1 of 5 providers | **Microsoft 365 tenant behind a Proofpoint gateway (2026-12-06):** fully authenticated (DKIM aligned, SPF, DMARC `reject`), greylisted on first contact, retried after 20 minutes, got the 402. The bounce came from the gateway, not M365. `555 5.7.1 ECONFRI 402` and the full price, token and link survived in the SMTP transcript. The human summary line was **truncated mid-token**, and the pay link was **rewritten by URL Defense** (`urldefense.com/v3/__<link>__;…$`): still reachable, but the reader no longer sees the recipient domain. Finding for phase 8: the draft can't rely on the person checking the link's domain in the bounce, because security gateways rewrite links; the page (served from the recipient domain, wallet-only, never a card) is the check that holds, and parsers must take the token from the `token=` field, not the link. Remaining: Outlook.com, Yahoo, iCloud, Fastmail |
| H7 | ✅ Passed 2026-12-06 | Sent as a test domain from the legacy server, which the domain's SPF allows but which can't DKIM-sign for it. SPF passed, no DKIM. Reputation was keyed `address#network`, with no `domain_scores` or `composite_scores` row for the domain. Scored 54.25 it was delivered; with scores lowered into the challenge band (34.25) it got the generic reject, `unauthenticated`, never a 402 |
| H4 | ✅ Passed 2026-12-06 | From an M365 sender: bounce → pay page → MetaMask → x402 facilitator on Base Sepolia → released. Clean run: settled 2.0 s and released 5.5 s after the click, in the mailbox at about 15 s, delivered once (receipts `0xec9e…`, `0x5e14…`; 1203 and 276 units). Findings: (1) the first release failed every retry, because Cloudflare's `send_email` only accepts allowlisted header fields: the released copy now keeps structural, threading and display fields only; (2) Cloudflare sets its own Message-ID, so the original travels in `X-Original-Message-ID`; (3) a release that fails every retry leaves the sender charged and the message undelivered: a dead-letter queue with an alert or a refund is needed before mainnet; (4) wallet setup (a testnet network to add, a token address per network) was the hardest step for an experienced user, which supports moving payment to sending services (draft 6.2.1). Resend deduplication is unit-tested; the live test moves to H6, whose agent resends from its own queue |
| H5 | ⏳ Testnet done | Payments of 1203, 276 and 14030 units settled on Base Sepolia, with the facilitator paying the gas (about 103k gas a settlement); the payer needed no ETH. **Finding:** the public x402.org facilitator's gas wallet ran dry mid-test (0.0000005 ETH), and every settlement through it then failed with `invalid_exact_evm_transaction_failed` while `/verify` still passed. A receiver that depends on one facilitator stops being payable. The pay Worker now lists several facilitators and fails over at settlement, which is safe because an EIP-3009 nonce can be spent once; the H6 payment settled through the second (PayAI). The one mainnet payment is still to do |
| H6 | ✅ Passed (re-run 2026-12-07) | **Re-run on the fixed code:** signed payment settled (`0xe651…`), the paid copy was released to the destination, and the agent's resend 3 s later was dropped as a duplicate without touching the copy. **Correction to the first run (Round 6):** of the 5 messages released, 4 were delivered; the resend dropped as a duplicate also deleted the paid copy before release (R6-02, fixed 2026-12-07). Reference agent (`tools/econfri-agent`) sending as a test domain that publishes `_econfri` (policy and Ed25519 key, draft 6.2.1). Its mail passed SPF and DKIM, was greylisted and retried by the agent itself, and was delivered at a neutral score. With its scores lowered: it read the 402 in the SMTP reply, recomputed the token from its own queue and matched it, asked its user (declining left the message held), and paid by x402 in an RFC 9421-signed request; one payment of 0.01403 USDC released the 5 messages waiting under the token (4 delivered, see the correction), and a resend of the paid message was accepted and dropped as a duplicate (`250`, "duplicate of a released message"). The receiver refused an unsigned payment for that domain (`403 service_payment_required`), and the browser page only pointed to the sending service. The agent refused a forged token, backscatter for mail it never sent, and a genuine token with the pay link on a look-alike host, and its own price cap (0.01) stopped a payment until raised |
| V2 (receiver policy) | ✅ Passed 2026-12-08 | Signed payment requests live with `_econfri-pay` records (`t=y`) on both test zones. The reference agent got a 402 with `c=`, and `check-request` passed all five checks against real DNS; a changed or missing `c=` failed check 2, and a swapped payee failed check 4. Details and V1/V3 status: [receiver-policy](../receiver-policy/README.md#validation) |
| H8, H9 | ⏸️ | Wait for H1 data |

### Labelling (H1, H2, H9)

No separate store: this is a filter, and Cloudflare already keeps the logs. Every message logs one `shadow:` or `enforce:` line with the full analysis (verdict, score, authentication, identity), visible in Workers Logs, and the delivered copy carries `X-Edge-Mail-Shadow`, `-Verdict` and `-Score` headers. Wanted or unwanted is judged at the end of the period from those.

### Cut-over notes (nexustech, 2026-12-06)

- Email Routing manages the zone's MX itself; the API refuses manual MX records. A second SPF record blocked its auto-configuration, so the SPF records were merged first (keeping the existing includes).
- After the old MX was removed, the routing MX was listed by the API but not served by the authoritative nameservers. Re-running `wrangler email routing enable` republished it. Mail sent during the gap was queued by senders (no MX means retry, not bounce).
- Rollback: restore the previous apex MX from the DNS backup (kept outside the repo) and disable routing.

## Order

```mermaid
flowchart TD
    subgraph Done[Done 2026-12-06]
        H7[H7 spoof test ✅]
        P5[Phase 5 pay Worker ✅]
        H4[H4 pay and release once ✅]
        H6[H6 reference sending agent ✅]
    end
    H1[H1/H2 shadow mode<br/>nexustech, to 2026-12-20]
    H3[H3 bounce rendering<br/>1 of 5 providers]
    H5[H5 fees: testnet ✅<br/>one mainnet payment]
    H1 --> H8[H8 trajectory replay]
    H1 --> H9[H9 enforce, 2 weeks]
    H4 --> D[Phase 8: draft updated with results]
    H6 --> D
    H3 --> D
    H5 --> D
    H8 --> D
    H9 --> D
    D --> R[Phase 9: release recovery<br/>DLQ, reconciler, refunds]
    R --> M[Production use on mainnet]
```

- **The shadow period runs in the background** until 2026-12-20; H8 and H9 follow it.
- **H3** needs the remaining providers (Outlook.com, Yahoo, iCloud, Fastmail) whenever accounts are to hand.
- **H5's single mainnet payment** (0.0001 USDC) doesn't wait for phase 9: its exposure is negligible.
- **Phase 8 first pass done (2026-12-07):** the draft reflects H3–H7 and the Round 6–7 resolutions; a second pass adds H1, H2, H8 and H9 after the shadow period.
- **Phase 9, [release-recovery](../release-recovery/README.md), is last** (owner, 2026-12-07). It gates production use on mainnet. Its tests, run on testnet:
  - **R1:** an unverified forward destination (a permanent failure) moves to `refund_pending`; the refund is paid after the refund window and confirmed on-chain; the copy is never delivered.
  - **R2:** a forced transient failure is retried past a short test deadline, then refunded.
  - **R3:** a delivery that succeeds inside the refund window cancels the refund.
  - **R4:** a resend after a refund is challenged again, not dropped (C3).
  - **R5:** a Worker killed between settling and recording it: the reconciler finds the payment on-chain, releases the messages, and the payer isn't charged again (C2).
  - **R6:** a wave of failures trips the circuit breaker, and no automatic refund is paid until it's cleared.

## Out of scope here

- Real spammer behaviour at scale and the abuse model's parameters. That is the measured half of the scale spike in [challenge-flow/abuse-model.md](../challenge-flow/abuse-model.md); H3 covers only its bounce-rendering part.
- Adoption. It's planned for (the deployment path), not tested.

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **H6 corrected (R6-02).** The H6 payment released 5 messages, but only 4 were delivered: the agent's resend 7 s after paying was correctly dropped as a duplicate, and the filter then deleted the paid copy before the release job sent it. Fixed in Round 7 and **re-run on 2026-12-07: passed** (paid copy delivered, resend dropped, copy untouched).
- **H1 (R6-03).** Shadow-mode first contacts before 2026-12-07 were greylisted and never scored. The H1 analysis must exclude them or count them separately; the fix is live.
- **H5 (R6-25).** Also record who pays settlement gas at volume.
- **H9 (R6-18).** The throw→421 canary must run before enforce on a real domain.

## Relationships
- Tests: [filter-pipeline](../filter-pipeline/README.md), [challenge-flow](../challenge-flow/README.md), [pay-worker](../pay-worker/README.md), [scoring-core](../scoring-core/README.md), [delivery](../delivery/README.md)
- Feeds: the Internet-Draft and whitepaper (phase 8)
