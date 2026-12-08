# cloud-smtp (Edge Mail gateway) — Design Status

**Current Round**: Round 9 — release recovery verified twice more; a model-checking spike is needed before it can be Stable
**Last Updated**: 2026-12-07
**Source**: "Edge Mail: Rust-on-Workers Redesign of cloud-smtp", rev 37 (https://claude.ai/artifact/P2ZpaT3SzPv7hJSy7PHRpq), archived in [archive/](archive/edge-mail-design-doc-rev37.txt), with the owner's answers of 2026-12-04 applied on top.

## Scope

cloud-smtp is **the gateway and the filter only**. It receives mail through Cloudflare Email Routing, decides whether to accept it, charge for it (402) or reject it, and then delivers it. Delivery means one of two things: forwarding to another SMTP server as an MTA, or accepting the mail and calling an API.

Storage moves to a **separate storage Worker or project**, outside this repo. That covers hashed objects, stripping to new text, threading, tags, mail-api, the IMAP bridge, import and sign-in. Those sections of the source doc are out of scope here. They are kept in the archive for the storage project.

All Go code is treated as dead. It moves to `legacy/go/` as reading material only: no Go CI and no requirement to match it test for test.

## Design Coverage Matrix

| Concept | Phase | Level | Complexity | Round 1 | Status | Risk | Ready? | Notes |
|---|---|---|---|---|---|---|---|---|
| [repo-scaffold](concepts/repo-scaffold/README.md) | 0 | 🔧 Plumbing | 🟦 Simple | ✅ | 🟡 Stable | ✅ None | ✅ Built | Phase 0 done: tests, clippy, wasm32 and `wrangler deploy --dry-run` pass for filter and pay |
| [worker-topology](concepts/worker-topology/README.md) | 0 | 🛣️ Highway | 🟨 Moderate | ✅ | 🟠 Evolving | 🟢 Low | ✅ Built | Bindings validated by dry run; real resource IDs in phase 1 |
| [d1-schema](concepts/d1-schema/README.md) | 0 | 🔧 Plumbing | 🟨 Moderate | ✅ | 🟠 Evolving | 🟢 Low | ✅ Built | `migrations/rep`, `migrations/dir`; `payment_receipts` audit table added |
| [challenge-flow](concepts/challenge-flow/README.md) | 3–5 | 🛣️ Highway | 🟥 Critical | ✅ | 🟠 Evolving | 🟠 Uncertain | 🟡 Filter side built | **Option C only**: no payment emails (option D reply removed); 402 only for SPF-authenticated senders; same-domain pay link. [Abuse analysis](concepts/challenge-flow/abuse.md); scale spike open |
| [delivery](concepts/delivery/README.md) | 1–3 | 🛣️ Highway | 🟧 Complex | ✅ | 🟠 Evolving | 🟠 Uncertain | ⏸️ | **Per domain**; API → storage Worker is the end state, forward → legacy server only for migration |
| [filter-pipeline](concepts/filter-pipeline/README.md) | 3 | 🛣️ Highway | 🟧 Complex | ✅ | 🟠 Evolving | 🟢 Low | ✅ Built | Lookups, greylist, rate limits, Spamhaus (cached), trust + phishing + rules, verdict, delivery, feedback consumer, shadow mode per domain |
| [scoring-core](concepts/scoring-core/README.md) | 2 | 🏘️ Neighborhood | 🟨 Moderate | ✅ | 🟠 Evolving | 🟢 Low | ✅ Built | One trust score drives the gate; complaints capped at 25 and counted once per recipient. Reputation, identity (PSL), trust, rules (`header_contains` evaluated), phishing, `gate::decide` |
| [gate-economics](concepts/gate-economics/README.md) | 2 | 🏘️ Neighborhood | 🟦 Simple | ✅ | 🟡 Stable | 🟢 Low | ✅ Built | B = 0.0001 USD; `price()` and `token_hash()` in core with tests |
| [proposal-validation](concepts/proposal-validation/README.md) | 3–8 | 🛣️ Highway | 🟧 Complex | ✅ | 🟠 Evolving | 🟡 Medium | ⏸️ | H1–H9 with tests and pass marks, then phase 9 (release recovery, tests R1–R6). H4, H6 (re-run), H7 passed; H3 1 of 5; H5 testnet done; H1/H2 shadow period on nexustech until 2026-12-20 |
| [pay-worker](concepts/pay-worker/README.md) | 5 | 🏘️ Neighborhood | 🟨 Moderate | ✅ | 🟠 Evolving | 🟡 Medium | ✅ Built | x402 v2 on Base Sepolia via x402.org; Token DO; release by send_email. H4 passed (released 5.5 s after payment). Failed releases: see release-recovery |
| [release-recovery](concepts/release-recovery/README.md) | 9 | 🔧 Plumbing | 🟧 Complex | ✅ | 🟡 Stable | 🟡 Medium | ⏸️ Design only | Model-checked (`core::recovery`): every interleaving of consumers, crashes, leases, DLQ, reconciler, refunds and operator actions keeps the rule; the checker catches the earlier Critical bugs when they're reintroduced. The settlement journal joins the model in build step 1 |
| [receiver-policy](concepts/receiver-policy/README.md) | 10 | 🛣️ Highway | 🟨 Moderate | — | 🟠 Evolving | 🟢 Low | 🟡 Built, live (`t=y`) | `_econfri-pay.<domain>` publishes payee, price basis, binding `max`, signing keys. PKCE: `c=` in the reply, signed payment request (JWS) with the verifier in the 402, checked by the wallet or sending service. From the first outside review of the draft. Steps 1–4 built and live 2026-12-08, records published in test mode; V2 passed |

Legend: 🟢 Converged (no change 2+ rounds) · 🟡 Stable · 🟠 Evolving · 🔴 Exploring · ⚠️ Conflicting.

**Scenario Validation gate**: run @ Round 6 (all six perspectives, all concepts, draft and whitepaper): 1 Critical, 17 High, 8 Medium, 2 Low after merging 58 raw findings (the working analysis is kept outside the repo; the issues are summarised under Recent Decisions and in each concept). All resolved in design in Round 7; four built defects fixed in code. Must re-run once concepts are Stable again, before any is marked Converged.

**Implementation readiness**: phases 0–5 are built and validated in part (see proposal-validation). Remaining order: H1/H2 shadow period → H8, H9; H3 providers; H5 mainnet payment → phase 8 (draft) → **phase 9 release recovery** (design only; must be 🟢 Converged before it's built).

## Changes from the source doc (owner, 2026-12-04)

| # | Source doc said | Now |
|---|---|---|
| 1 | Cost about 0.01 USD at 45 to 500 USD at 10, matching Go | New convex curve at microtransaction scale. It must scale, and no rounding to cents. What matters is willingness to pay, not the amount ([gate-economics](concepts/gate-economics/README.md)) |
| 2 | Queue contract "follows Go DeliveryEnvelope" | The contract follows Cloudflare's Email Workers message shape. Go naming is dropped ([delivery](concepts/delivery/README.md)) |
| 3 | Token = sha256(mtaDomain‖‖mailFrom‖‖rcptTo) | Single pipe `\|` separator |
| 4 | D1 and R2 bindings both named `MAIL` | Renamed using Cloudflare's conventions ([worker-topology](concepts/worker-topology/README.md)) |
| 5 | Recipient API backend "kept" in one section and "dropped" in another; ingest, mail-api and IMAP in this repo | Gateway and filter only. Delivery = forward as MTA, or accept and call an API. Storage is a separate Worker |
| 6 | Pay routes copy Go's `/pay?token=`; hold and release | No Go compatibility. Reject-for-retry with a payment signal vs hold and release goes to CDS ([challenge-flow](concepts/challenge-flow/README.md)) |
| 7 | "Earlier ingest design wins" | Not in this repo or on this machine. The owner will supply it from another PC. Out of scope here anyway (storage) |
| 8 | TOKEN DO bound by filter and pay | Class defined in pay; filter binds it with `script_name` |
| 9 | Go kept as parity reference with tests | Everything moves to `legacy/go/`; treated as dead |
| 10 | "Current server" | A self-hosted legacy mail server; addresses are in the local `.env` (`LEGACY_MAIL_*`, see `.env.example`). **Test domain: `nexustech.com.au`** (already on Cloudflare DNS; its MX currently reaches the legacy server through Cloudflare's `_dc-mx` origin record) |

## Risk & Unknowns

**High-risk items**:
- **Live mail on the test zone** (🟠, Round 3). The spikes and shadow mode use `nexustech.com.au`, which is already on Cloudflare. Its MX reaches the legacy server today, and enabling Email Routing on the apex would repoint it. Email Routing refuses to onboard a zone with non-Cloudflare MX records, so it can't run beside live mail. **Phase 1 spikes therefore run on `opencall-api.com`** (on Cloudflare, no prior MX, no live mail). Email Routing was enabled there on 2026-12-04, with the catch-all set to `edge-mail-filter`. Moving nexustech's live mail is deferred to shadow mode. **Done 2026-12-06**: nexustech is on Email Routing in shadow mode.
- **No 4xx from Email Routing** (📚 documented). Any "deny for retry" is a permanent 5xx, so the sending MTA will not retry by itself. This drives challenge-flow.
- **workers-rs is Beta** (📚). `mail-parser` on wasm32 is not yet confirmed. Phase 0 CI's wasm32 build is the first check.
- **Forward destinations must be verified addresses** (📚). This limits the forward option in delivery.

**Phase 1 spikes** (on `opencall-api.com`, 2026-12-04):

| Spike | Result |
|---|---|
| `smtp.remote-ip` in Authentication-Results | ✅ Present for IPv4 and IPv6. Cloudflare quotes IPv6 values; the parser unquotes them |
| SPF, DKIM, DMARC from the trusted header | ✅ Cloudflare emits two SPF clauses (`smtp.helo`, then `smtp.mailfrom`); the mail-from result is the one used |
| `mail-parser` on wasm32 under workers-rs | ✅ Builds and parses headers: 17 ms CPU cold, 3–13 ms warm |
| R2 write, Queue send, Rate Limiting binding | ✅ All work from the email handler |
| `setReject` reason reaches the sender's DSN | ✅ Cloudflare wraps it as `555 5.7.1 <reason>. <ref-id>`. Gmail kept 1,000 chars and Postfix kept 2,000, untruncated. At 4,000, Gmail still kept everything (so Cloudflare passed at least 4,000 untruncated), while Postfix cut the reply at exactly 2,048 chars including `555 5.7.1 ` (its default `line_length_limit`), dropping Cloudflare's ref-id. RFC 5321 caps reply lines at 512, so essentials stay first and short (~210 chars today) |
| `forward()` to the legacy server | ✅ Delivered in ~12 s with our `X-` header. The sender's DKIM survives; Cloudflare applies SRS to the envelope sender, adds its own DKIM and an ARC seal (`cv=pass`). **But `forward()` does not retry a downstream 4xx**: it fails at once (`transient error (450)`), so a brief downstream hiccup must not become `setReject`. Re-run on 2026-12-06 with the legacy server's postscreen after-220 tests off: accepted on the first try, 12 s end to end |
| Handler error → temporary failure? | ✅ **Yes (undocumented).** When the email handler throws, the sender gets a temporary failure: Gmail retried the same message 6 min later (14:42:40, 14:48:43). The reply is `421 4.3.0 Upstream error` plus a link to Cloudflare's postmaster page, with no text of ours. Gmail retries for about 2 days. This reopens challenge-flow (option D) and makes greylisting possible again |
| Unintended consequences at scale (toll receivers, bounce amplification, user conditioning) | 🟡 **Modelled** 2026-12-06 ([abuse-model.md](concepts/challenge-flow/abuse-model.md)): as planned, ECONFRI added about 210 k card captures per 1 M attack messages; with DKIM-aligned issuance and attribution plus payment only in the sender's provider UI, the excess falls to about 10 k (residual habit), and below today with provider hygiene. Adoption is planned for, not modelled: see the deployment path. Measured validation still open |
| Spamhaus DQS from the Worker | ✅ HTTPS API (`apibl.spamhaus.net/lookup/v1/<ZONE>/<query>`, bearer key): `200` + codes = listed (`[1002,1010,1004]` for 127.0.0.2: SBL, PBL, XBL; `[2002]` for dbltest.com), `404` = clean. IPv6 accepted. 16–73 ms per lookup from the Worker. DNS through 1.1.1.1 works too, but HTTPS is one authenticated call |

## Open Questions

### Blocking
None for phase 0 or 1. Resolved in Round 2: challenge-flow = option C; delivery = per domain.

### Non-blocking
3. What is the "MTA domain" in the token hash, given that Email Routing hides HELO and rDNS? Candidates: DKIM `d=`, SPF `smtp.mailfrom` domain, or the From domain.
4. ~~Which domains go first in shadow mode?~~ nexustech.com.au (2026-12-06).

## Recent Decisions
- 2026-12-08: **Protocol code split out as `econfri-core`** (owner). `gate`, `token`, `payreq`, `x402` and `httpsig` move to `crates/econfri`, published to crates.io with its own version, so other implementations and the private mail store share one copy. `edge-mail-core` re-exports them, so existing paths are unchanged. Releases go out from a tag `econfri-core-v<version>` via crates.io trusted publishing.
- 2026-12-08: **`t=y` means testnet coins only** (owner). In `_econfri-pay`, `t=y` ties the receiver to test networks: every `pay=` network must be one, payers refuse any other (an unknown network counts as mainnet), and failed signed-request checks may be reported rather than refused because nothing of value moves. `t=n` or no tag is required for mainnet, and testnet stays acceptable without `t=y`. Enforced in core (`payreq::is_testnet`, `CheckError::MainnetWhileTesting`), the pay Worker (`POLICY_TESTING`) and the reference agent. Kept as an adoption path: receivers can switch on in test mode with worthless coins. See receiver-policy.
- 2026-12-08: **Signed payment requests switched on; V2 passed** (owner). Selector `pay1`, published `max` 1 USD, `_econfri-pay` policy and key records on both test zones with `t=y`. Live: the reference agent's challenge carried `c=`, and its signed request passed all five checks against DNS; tampered `c=` and a swapped payee failed. V1 accepted on the earlier DSN tests (`c=` rides in the same reply text); V3 is unit-tested only. See receiver-policy.
- 2026-12-08: **Challenge reason on the hold; page worded from it** (owner). The direct page said "doesn't know you yet", which is wrong: unknown senders start at the threshold and aren't challenged. Holds now record `reputation` or `first_contact_volume` and the page words itself from them. See pay-worker.
- 2026-12-08: **Receiver policy build started** (owner). Signed payment request (JWS EdDSA in `extra.econfriRequest`), `c=` in the reply with one verifier per token, `max` enforced at hold time, and the five checks in core and the reference agent (`check-request` verifies without paying). Off until `REQUEST_SIGNING_SELECTOR` is set and the `_econfri-pay` records are published, which needs the owner's say-so. See receiver-policy.
- 2026-12-08: **Greylist key drops the envelope sender for DMARC-passing mail** (owner). Verification-code services use a new return path per message, so each resend was a new triplet and was deferred again. The key is now `(aligned domain, rcpt)` with a DMARC pass, and the full triplet with the client network otherwise. Skipping greylisting for DMARC-passing mail altogether is deferred until the shadow data is in.
- 2026-12-07: **Three hand-off rules** (owner). (1) Payment tokens stay per exact address, plus tag included: each message is a token and a payment, so paying once for `dan@` never opens `dan+anything@` to a flood. The store may consolidate plus addresses into one mailbox; that costs legitimate senders nothing. (2) Aliases to addresses off our domains (e.g. `accounts@` to an outside provider) are a pre-storage route, out of scope for the store; planned for the next version. (3) A catch-all is an alias with local part `*` naming a collector, as in Modoboa. In API mode, mail for an address nobody has reaches the store only when a collector is configured; the old `catch_all` flag now applies to forward mode only.
- 2026-12-07: **Hand-off to the mail store, and no mailbox oracle** (owner). The gateway decides whether a recipient exists from one `DIR_DB` lookup, with no per-address Cloudflare setup. An unknown recipient is rate-limited and greylisted exactly like a real one, then gets the one policy reject; shadow mode rejects it at once instead of delivering it. The API message is now a typed contract (`core::handoff::Delivery`) with the original recipient, Message-ID and checked reputation keys, so the store can send feedback. Fixed: API-mode holds recorded the store's name as the destination, and API-mode releases staged the rewritten copy (R6-26 built). Draft: temporary failures must not distinguish valid from invalid recipients either.
- 2026-12-07 (Round 10): **The allowance scales with domain size** (owner: 20 new recipients is spam to a 45-person business). `allowance = min(ceiling, max(floor, ceil(share × mailboxes)))`. Published first-contact addresses (sales@, info@) don't count; nonexistent recipients do. DNS `fc=` publishes only the guaranteed floor, since the computed value would leak the mailbox count, and the toll test uses the floor. Share, floor and ceiling defaults come from H1 data.
- 2026-12-07 (Round 10): **First-contact allowance** (owner). The aim is to end mass spam campaigns, while legitimate cold outreach pays a little, like postage. Authenticated first contact is free only up to a published allowance `fc=<recipients>/<hours>` per unknown MTA domain per receiving domain. Beyond it the sender pays the base price (never more while unknown), which closes the gap of burning a fresh domain for its first wave. The toll-receiver test (11.8) becomes 'challenged within the published allowance'. Economics in the draft intro: Spamalytics (Kanich 2008) puts spam revenue under 0.00001 USD a message, against a 0.0001 USD base. Draft 1, 4.1 (c), new 4.5, 6.4 `fc`, 11.8, 11.10; whitepaper. Build: filter counts distinct recipients per unknown MTA domain (phase 10). The default allowance is set from H1 shadow data, not picked now.
- 2026-12-07 (Round 10): **Direct payment stays in stage 1** (owner). The stricter option (only sending services pay, so no person ever sees a link) was rejected: some risk has to be accepted for the reward of cutting spam on participating services, and stage 1's controls bound that risk.
- 2026-12-07 (Round 10): **Deployment stages** (owner: as safe as possible until both sides support ECONFRI, and a pathway that secures it at scale). Draft 11.10: stage 0 pilot (shadow, testnet); stage 1 receiver only, limited, with mandatory signed requests, a fixed `pay.<domain>/t/<token>` host people can type, rare low challenges, a per-domain kill switch, and forgery reporting; stage 2 sender services and wallets verify; stage 3 direct payment ends and no person is ever asked to pay from a message, so any such request is fraud by definition. Moves are gated on measurements, not dates. Providers that present challenges in their own UI must not also show the bare link (11.7).
- 2026-12-07 (Round 10): **Receiver policy and signed payment requests** (owner, after the first outside review of the draft). A receiving domain publishes `_econfri-pay.<domain>`: payee, `basis`, `base`, a binding `max`, and signing selectors `s=`. Verification is at payment time (owner, PKCE): the reply carries only a code challenge `c=`; the 402 carries a signed request (JWS) with the code verifier, the Message-ID hashes, payee and amount; the wallet or sending service makes five checks, including that the transfer matches the signed payee. A page can't vouch for itself. Payment page offers a postmaster contact. Draft 5.1, 6.4, 6.5, 11.6 (e)(h), 11.7, 12.4, A.4.
- 2026-12-07: **Release-recovery spike passed.** The per-message state machine is pure code in `core::recovery`, with an exhaustive explorer over every interleaving and crash point. It passes, and it catches the Round 9 Critical and a missing lease fence when either is reintroduced. release-recovery is 🟡 Stable; the settlement journal is added to the model in build step 1.
- 2026-12-07 (Round 9): **Release recovery verification.** Two more review passes. Each found one Critical, each a different route that could refund a message which may already have arrived.
  - **Root-cause fix:** one predicate, `may_have_arrived` (= the sticky `possible_delivery` or `outcome_unknown`), now guards every route to a refund, inside the compare-and-set.
  - **Also fixed:**
    - `released/` markers carry the `settlement_id`;
    - `lease_id` fencing;
    - `next_attempt_at`;
    - block-pinned chain reads;
    - refund-only items for a late-executed failed authorization;
    - refund resubmission and key retention;
    - blocklist confirmed before `unrefundable`.
  - **CDS signal:** a new interleaving bug in every pass means paper review has diminishing returns. Before Stable, a **spike** writes the state machine as pure code in core and model-checks every interleaving and crash point against the rule. This becomes phase 9 build step 0.
- 2026-12-07 (Round 8): **Release recovery consolidated and red-teamed** ([release-recovery](concepts/release-recovery/README.md)).
  - **Spike passed:** a public facilitator settles a transfer to an arbitrary address (tx `0x50f0bcb4…`), so refunds go through facilitators with no gas wallet of our own.
  - **First review:** 2 Critical, 3 High, 8 Medium, 4 Low.
  - **Second review:** 1 Critical, 1 High, 6 Medium, 4 Low.
  - **All fixed in design.** Key changes:
    - the journal is written first, insert-only, with the quoted set;
    - `settlement_id` = keccak(network, asset, payer, nonce), because a nonce is unique only per payer;
    - paid copies are staged before settlement;
    - a lock tagged with the settlement;
    - consumer leases and reclaim;
    - compare-and-set on every transition;
    - `outcome_unknown`, so a possible delivery goes to an operator and is never refunded automatically;
    - the live flow never marks a submitted payment failed;
    - a late-executed failed authorization is refunded;
    - an `unrefundable` state for blocklisted payers;
    - scoped breakers;
    - no fixed lifecycle on `paid/`.
  - **Interim risk in built code (R6-05):** the pay Worker reopens a token when the chain says "unused" right after a settle failure, though a facilitator could still broadcast before `validBefore`. Phase 9 step 1 removes it; it is exposed only on testnet.
- 2026-12-07 (phase 8, first pass): **Internet-Draft updated to the built and validated design.**
  - **Challenge format and profiles:**
    - a self-identifying challenge text (`ECONFRI 402 price= token= pay=`, with the token field authoritative);
    - two profiles: temporary at RCPT TO, and hold-and-release after DATA;
    - a hosted MX may challenge without the EHLO keyword.
  - **Payment:**
    - quotes as fixed, listed sets;
    - the delivered-or-refunded rule, with refund delays allowed and no refund ever announced or claimed by email;
    - no failure is reported until settlement is checked;
    - payee published at `_econfri-pay.<domain>`.
  - **`_econfri` rules:** versions fail closed, plus revocation, a testing flag, delegation by CNAME, and DNS failures not reopening direct payment.
  - **Tokens and senders:**
    - per-message states;
    - 72 h default expiry and a 7-day cap;
    - MTA domain = the aligned DKIM signature's organizational domain;
    - lowercasing and the `|` rule;
    - SPF-only senders refused, not challenged;
    - payment neutral, unpaid expiry may lower reputation.
  - **Security:**
    - wallet signature phishing (11.6 g);
    - laundering (11.9);
    - token privacy;
    - complaint rate.
  - **Also new:** Implementation Status (RFC 7942) with the H3–H7 results, and an example hold-and-release session.

  A second pass follows the shadow period (H1, H2, H8, H9).
- 2026-12-07: **H6 re-run passed** on the fixed code: signed payment, paid copy released and delivered, resend dropped without touching the copy. Wrangler configs now come from committed templates and GitHub secrets ([DEPLOY.md](../../DEPLOY.md)).
- 2026-12-07 (Round 7): **Round 6 findings resolved.**
  - **Fixed in code** (deployed):
    - **R6-02:** a resend no longer deletes a paid held copy; release needs a marker to treat a missing copy as done. This lost one paid message in H6, so H6 is corrected and needs a re-run.
    - **R6-03:** shadow mode scores first contacts and only notes the would-be greylist; H1 data from before the fix is flagged.
    - **R6-04:** a payment releases exactly the set quoted at `/begin`.
    - **R6-05:** the chain is checked before telling a payer nothing was charged.
  - **Owner decisions:**
    - Payment covers a **quoted set**, listed in the 402, payable whole or in part (replacing the running total).
    - Payment is **reputation-neutral** but attributable, and an unpaid expiry gives a small penalty.
    - **Direct payment stays** for the pilots, with mitigations: the only genuine request named, the payee published in DNS, a per-domain switch, and signature capture as a tripwire.
  - **Design resolutions** are written into each concept's "Round 6–7 resolutions" section:
    - **R6-01, Critical:** feedback retention, a complaints table, and payment data in its own `PAY_DB`.
    - **R6-07 to R6-26:** fail-closed `_econfri`, release laundering, complaint rate, network on settlements, re-resolving the destination at release, consumer throughput, expiry by DO alarm, the throw→421 canary, all DKIM clauses, custom-domain delegation, release-recovery internals, a private pay link, last-good config, a direct-payment switch, facilitator capability, and the API-mode release.
  - **Churn:** medium (five concepts back to Evolving), as expected after a full scenario run; no conflict reopened.
  - **Whitepaper updated to the resolved design:** the 3.2 flow is now hold and release after DATA; SPF-only senders are refused, not charged; payment is neutral and unpaid expiry costs a little; 6.1 drops the removed option D; new 6.2 validation results; direct-payment narrowing and `_econfri` records in section 7; new objection on refunds. The Internet-Draft's matching changes (R6-13: Email Routing profile, hold and release, per-tuple tokens, 72 h, 7.3/7.4 fields, expiry in the 402) remain phase 8.
- 2026-12-07 (Round 6): **Scenario Validation gate, full rigour.** Six agents (happy path, adversarial, failure, scale, integration, evolution), 48 scenarios against all 11 concepts, the draft, the whitepaper and the built code. 58 raw findings merged into 26 issues.
  - **Critical:** D1's 10 GB cap reached in about four weeks at 1M messages a day.
  - **High in built code:**
    - a resend deletes the paid copy;
    - shadow mode never scores first contacts;
    - a payment releases messages held after the quote;
    - failover can hide a payment that went through;
    - `_econfri` fails open;
    - the release rewrite launders mail;
    - and more.
  - **High in design and docs:**
    - signature phishing on direct payment;
    - complaint poisoning;
    - payment's reputation effect;
    - the running total;
    - draft and whitepaper drift;
    - the rail cutover.
- 2026-12-07 (Round 5): **Release recovery made a concept and integrated** ([release-recovery](concepts/release-recovery/README.md), phase 9, last in the plan by owner decision). Conflicts found and resolved:
  - **C1 (High):** paid copies would be deleted by the unpaid-mail expiry (72 h) and the 7-day R2 cap. They now move to `paid/`, with a 14-day backstop.
  - **C2 (High):** the built 120 s settling timeout could reopen a token while money might have moved. A journaled settlement's lock is now released only by `/end` from the pay flow or the reconciler.
  - **C3 (High):** a refunded message stayed in the duplicate set, so a resend would have been silently dropped. Refunded ids are forgotten before the refund.
  - **C4:** worker-topology gains the DLQ, the cron, `REFUND_WALLET_KEY`, `ALERT_TO` and a restricted `ALERT_MAIL` binding.
  - **C5:** d1-schema plans `rep/0003` (`settlements` replaces `payment_receipts`, plus `release_items`).
  - **C6:** pay-worker's current unknown-outcome behaviour is marked as superseded.

  **Churn:** low. One new concept; integration notes in five others, with no redesigns. Validation plan order updated, with phase 9 tests R1–R6.
- 2026-12-06 (Round 4): **Release recovery designed** ([release-recovery](concepts/release-recovery/README.md), not built). Every paid message ends delivered or refunded to the paying address, never both. A write-ahead settlement journal and an on-chain reconciler (`authorizationState`) close the unknown-settlement gap; a DLQ requeues transient failures until a 24 h delivery deadline. Owner decisions: refunds wait out a refund window (default 72 h, like card refunds) for risk protection, during which delivering instead cancels them; sub-cent refunds are automated; float and per-time-slice limits are risk-evaluated and variable, with bootstrap defaults (velocity against the baseline failure rate, concentration, liquidity, a circuit breaker); review delays but can't withhold; partial refunds; alerts go to postmaster@ by default. A refund goes from a separate float wallet through the facilitators, with a nonce derived from the message, so the contract accepts it only once. No refund is ever requested or announced by email.
- 2026-12-06 (Round 4): **H6 passed**: `_econfri` records specified in draft 6.2.1 (policy `v=ECONFRI1` at `_econfri.<mta-domain>`, Ed25519 keys at `<selector>._econfri.<mta-domain>`, RFC 9421 signature over `@method`, `@target-uri`, `payment-signature`, keyed under the token's own MTA domain). A reference agent paid only for its own mail, refused forged and backscatter challenges, and its resend was deduplicated. **H5 finding:** the public facilitator ran out of gas; the pay Worker now fails over between facilitators.
- 2026-12-06 (Round 4): **H4 passed**: a person paid from the bounce with a browser wallet, and the held message was released 5.5 s later and delivered once. Released copies keep only header fields Cloudflare's `send_email` allows, and carry the original Message-ID in `X-Original-Message-ID`.
- 2026-12-06 (Round 4): **Phase 5 pay Worker built and deployed on Base Sepolia** ([pay-worker](concepts/pay-worker/README.md)). Owner decisions: a released copy is re-sent with From rewritten via the recipient domain (original in Reply-To and Original-From); one payment releases every message waiting under a token, priced as their sum; the testnet receiving key is generated and kept outside the repo. **H3, first provider:** a Microsoft 365 tenant behind Proofpoint keeps the 402 in the SMTP transcript but truncates the summary line and rewrites the pay link through URL Defense, so the draft can't rely on people checking the link's domain.
- 2026-12-06 (Round 4): **nexustech.com.au moved to Email Routing in shadow mode** (owner go-ahead). Catch-all to `edge-mail-filter`, forwarding to the existing mailboxes; the shadow period (H1/H2) runs to 2026-12-20. Verdicts are read from Workers Logs and the delivered headers; no separate stats store (owner: Cloudflare already provides logging). **H7 passed**: a domain spoofed through its own SPF gets no 402 and no domain reputation.
- 2026-12-06 (Round 4): Validation plan written ([proposal-validation](concepts/proposal-validation/README.md)): nine hypotheses from the proposal's claims, ordered so the two-week shadow period starts first.
- 2026-12-06 (Round 3): **Payment is x402 token exchange from supported wallets only. No cards or bank rails, no exceptions, at any stage** (owner: the "no wallet" problem is accepted). This is what makes "a page asking for a card is fake" hold from the first pilot. Draft 6.2 now specifies x402; card and bank payment is forbidden.
- 2026-12-06 (Round 3): **Abuse model run.** Five scenarios (forged notices, toll receiver organic and with a spoof of your domain, honest-receiver backscatter, reputation poisoning) under five policies. Decisions: (1) **built**: a 402 needs SPF plus DKIM from the MAIL FROM organization, and reputation is attributed to a domain only with its DKIM; unsigned mail is keyed `address#network`. (2) **Payment moves to the sending service, provider by provider** (owner correction): the bounce keeps a payable link for the early days. Once a sending service publishes an ECONFRI key, its users' tokens can only be paid by that service, signed, after it matches the bounce to mail it sent and its user confirms. Draft 4.4, 6.2.1, 6.2.2, 10.1, 11.6–11.8; pay-worker phase 5 has both paths. Adoption isn't modelled (owner: it can't be, only planned for). Instead the deployment path keeps the transition safe at any speed: direct payment never collects card details (wallet hand-off), the sender side is built before wide receiver rollout, each provider switches when it publishes its key, direct payment is removed before standards track, and tripwires speed that up.
- 2026-12-06 (Round 3): **No payment-request emails.** The option D reply was built and worked live, but the owner removed it: a receiver that emails payment requests makes forged ones believable. Every challenge is now a 402 reject plus a held copy, and only when SPF passed for the envelope sender. The pay link stays in the reject text, same domain only. Draft gains 11.6–11.8 (payment-request fraud, payer requirements, toll receivers and bounce amplification) and the single-`|` token. **Spike opened:** unintended consequences at scale, see [abuse.md](concepts/challenge-flow/abuse.md).
- 2026-12-06 (Round 3): Phase 3 filter built and live on `opencall-api.com` (enforce). Gmail test: greylisted, retried after 5 min 20 s from another IP in the same /64 and passed (key = DMARC domain); delivered at 62.5 with `X-Edge-Mail-*` headers; feedback consumer wrote all four identities (50 → 51). With scores lowered to 20: score 43, $0.000364, option D: `reply()` delivered the pay link and the thrown error kept the message queued at Gmail.
- 2026-12-06 (Round 3): Shadow mode applies the would-be outcome to reputation (source `shadow`), so scores are realistic when a domain switches to enforce. New domains start in shadow. Unknown recipients get the generic reject, not a fake 402.
- 2026-12-06 (Round 3): The five-signal trust score is the gate score, with reputation as signals. First contact is free for authenticated senders (62.5 with SPF + DKIM + DMARC); SPF alone pays about $0.0002.
- 2026-12-06 (Round 3): A complaint from a person takes at most 25 points, and each recipient counts once per sender. Two recipients complaining puts a new sender below the reject floor.
- 2026-12-06: `legacy/go/` deleted. It's in git history (last present at `52a8260`).
- 2026-12-06 (Round 3): Greylist at the edge for new or unknown senders, using the thrown-error 4xx. The triplet is keyed on the DMARC domain, or the client /24 or /64. The legacy server's greylisting and postscreen after-220 tests get turned off. See filter-pipeline.
- 2026-12-06 (Round 3): challenge-flow is a hybrid of C and D. DMARC pass gets a temporary failure plus one `reply()` with the 402 link, and the sender's server keeps the message. Anything else gets `setReject` with the 402 reason plus a held copy (C). C stays as a fallback switch.
- 2026-12-06 (Round 3): Spamhaus DQS spike passed once the key activated. Use the HTTPS API (`apibl.spamhaus.net/lookup/v1/<ZONE>/<query>`, bearer key) from the Worker rather than DNS-over-HTTPS.
- 2026-12-04 (Round 2): challenge-flow option C, reject and hold, with the held copy kept at most 7 days (hard cap), 72 h by default.
- 2026-12-04 (Round 2): Delivery chosen per domain. The goal is to move all mail hosting for many domains to the cloud and retire the self-hosted server.
- 2026-12-04 (Round 2): Gate base price 0.0001 USD. Proposed first rail: x402 with USDC on Base (BSV ruled out as political).
- 2026-12-04 (Round 2): Single-pipe token hash made unambiguous by barring `|` from `mta_domain` and `rcpt_to`. A test caught that a plain separator lets fields shift (Go's `||` had the same flaw).
- 2026-12-04 (Round 3): A thrown email-handler error reaches the sender as a temporary failure and is retried (Gmail, 6 min). Undocumented, so it's a platform risk. challenge-flow reopened with option D.
- 2026-12-04 (Round 3): Spikes confirmed client IP, auth results, mail-parser, R2/Queue/rate limiting and DSN reason delivery on live mail (Gmail, Postfix).
- 2026-12-04 (Round 3): Spike domain is `opencall-api.com`. nexustech.com.au can't onboard Email Routing while its live MX points elsewhere, so it waits for shadow mode.
- 2026-12-04 (Round 2): Phase 0 scaffold built. Go moved to `legacy/go/`; Wrangler via bun.
- 2026-12-04: Adopted CDS for the cloud-smtp redesign; workspace `docs/design/`.
- 2026-12-04: Scope narrowed to gateway and filter; storage split out.
- 2026-12-04: Go declared dead; moves to `legacy/go/`.
