# release-recovery

**Level**: 🔧 Plumbing · **Complexity**: 🟧 Complex · **Status**: 🟡 Stable (spike passed 2026-12-07: the per-message state machine is model-checked; the rest is design, not built) · **Phase**: 9 · **Last Updated**: 2026-12-07

Settlement journal, release, dead-letter queue, refunds and their risk controls for the [pay-worker](../pay-worker/README.md). Round 8 consolidated four rounds of changes (Rounds 4–7: the owner's decisions, conflicts C1–C6, Round 6 issues R6-xx) into this one design and settled its open questions. The history is in [Resolved in rounds 5–8](#resolved-in-rounds-58).

## The rule

> **Every settled payment ends, for each message it paid for, in exactly one of two outcomes: delivered, or refunded to the address that paid.**

Not "paid and lost", not "paid twice", not "refunded and delivered". Everything below exists to make that hold through crashes, outages, our own bugs and attackers.

Why it's needed: H4's first release failed every retry ("invalid headers set"), so the sender paid and got nothing; H6's first run lost a paid message to a resend (R6-02, fixed). A forward destination can lose its verification, Cloudflare can refuse a message, an outage can outlast the retries, and a facilitator can time out after broadcasting a transfer.

## Principles

- **Refunds are triggered only by our own failure to deliver.** No refund request, dispute form or support address. A refund needs no input from anyone, so it can't be phished, and there's no "claim your refund" message for fraudsters to copy. No refund is ever announced by email (draft 11.6 f).
- **A refund goes only to the address that paid**: the `from` of the settled EIP-3009 authorization, on the network it paid on.
- **Refunds are transfers like payments.** An EIP-3009 authorization from our refund wallet, settled through the same facilitators. No cards, no bank rails. *Spike, Round 8:* a public facilitator settles a transfer to an arbitrary address (0.001 USDC, tx `0x50f0bcb4…`, gas paid by the facilitator), so refunds need no gas wallet of our own.
- **The chain is the source of truth for money.** USDC's `authorizationState(authorizer, nonce)` says exactly whether a payment or refund happened. Recovery never guesses (built for settlement in Round 7, R6-05).
- **Exactly once by construction.** A refund's nonce is derived from what it refunds, so the contract itself rejects a second refund.
- **Favour the payer when in doubt.** A rare duplicate delivery beats a lost message; a refund beats keeping money for undelivered mail.
- **Refunds are not instant** (owner, 2026-12-06): a refund window, like card refunds, gives room to deliver instead and to stop abuse. **Review can delay, never deny.**

## Storage

All payment data lives in **`PAY_DB`**, a D1 database of its own (R6-01), so a full reputation database can never block money.

| Table | One row per | Key columns |
|---|---|---|
| `settlements` | payment attempt (write-ahead) | `settlement_id` (PK, see below), `token`, `nonce`, `network`, `asset`, `pay_to`, `payer` (`from`), `amount_musd`, `valid_before`, `quoted` (the quoted `[{message_key, price_musd}]`), `facilitator`, `state` (`pending`, `finishing`, `released`, `failed`), `tx`, timestamps |
| `release_items` | message per settlement | (`settlement_id`, `message_key`) PK, `token`, `price_musd`, `state`, `review_reason` (`risk`, `possible_delivery`), `lease_id`, `lease_until`, `outcome_unknown`, `possible_delivery` (sticky), `attempts`, `dlq_rounds`, `next_attempt_at`, `last_error`, `error_class`, `deadline`, `refund_after`, `review_until`, `refund_from`, `refund_nonce`, `refund_tx`, `delivered_at`, `refunded_at`, `updated_at` |

**`settlement_id` = keccak256(network ‖ asset ‖ payer ‖ nonce)**, encoded canonically: `network` as its CAIP-2 ASCII string (x402 network names such as `base-sepolia` are converted to CAIP-2 first), `asset` and `payer` as 20 raw bytes, `nonce` as 32 raw bytes, so a retry with a differently-cased address gets the same key. An EIP-3009 nonce is unique only per payer and is public once used, so it can't be a key on its own: a second payer could reuse it to collide with someone else's staged copies, items or refund (red team, Round 8). Every key, prefix and derivation below uses `settlement_id`.

`settlements` replaces `payment_receipts`, whose rows move to a read-only `legacy_receipts` table (see [Migration](#migration-and-deploy-order)). Indexes: `release_items (state, refund_after)` and `(state, deadline)` as partial indexes over open states; finished rows (delivered or refunded, older than 90 days) are archived to R2 and deleted (R6-10).

**R2 layout:**

| Prefix | Holds | Removed by |
|---|---|---|
| `held/<token>/<message_key>.eml` | unpaid held copies | the filter's expiry cron today (built), the token's DO alarm later (R6-17); R2 lifecycle 7 d backstop |
| `paid/<settlement_id>/<message_key>.eml` | copies quoted for payment, staged before settlement (C1) | release, refund, or the reconciler once a row is terminal. **No lifecycle rule:** an open item can outlive any fixed age (redelivery, review), so the reconciler deletes copies and alerts on open rows older than 14 days |
| `released/<token>/<message_key>` | empty marker: this message was sent (R6-02, built). Phase 9 stores the `settlement_id` in it, and a missing copy counts as sent only if the marker names the same settlement | R2 lifecycle 30 d |

## Payment, step by step

```mermaid
sequenceDiagram
    participant P as pay Worker
    participant T as Token DO
    participant R2
    participant J as PAY_DB
    participant F as facilitators
    participant C as chain
    P->>T: GET /state → the quote {ids, prices}
    P->>J: settlements: pending, with the quoted set (write-ahead)
    P->>T: /begin (settlement_id, quoted ids) → lock tagged with settlement_id
    P->>R2: copy each quoted held/ copy to paid/<settlement_id>/ (stage)
    P->>F: /verify, /settle (failover)
    alt settled
        P->>J: CAS pending → finishing (tx)
        P->>J: release_items (releasing), one per quoted message
        P->>T: /end (settlement_id, payment) idempotent → released ids
        P->>P: sendBatch release jobs {settlement_id, message_key}
        P->>J: finishing → released
    else refused before any /settle call (amount changed, busy, staging failed, /verify invalid)
        P->>J: CAS pending → failed; delete paid/<settlement_id>/
        P->>T: /end (settlement_id, none) → reopens
    else submitted but not confirmed
        Note over P,C: leave pending; only the reconciler decides, from the chain, after validBefore
    end
```

- **Journal first (Round 8):** the `pending` row, with the quoted set, is written *before* `/begin`. The insert is **insert-only**: if a row with that `settlement_id` exists (a retried request, the same signed payment sent again), the flow returns that row's status and stops, without `/begin` (red team 2, B). Every settlement transition is a compare-and-set from `pending`, and staged copies are deleted only after the CAS to `failed` succeeds. Every lock therefore has a journal row, and every crash leaves something the reconciler can resolve. `/begin` takes the `settlement_id` and the quoted ids; if the DO's quote has changed meanwhile, it refuses (`amount_changed`) and the row is marked `failed`: nothing was submitted.
- **Staging before settlement:** the quoted copies are copied to `paid/<settlement_id>/` *before* the payment is submitted, so a paid message's copy is never within reach of unpaid-mail expiry, however long a crash or the reconciler takes. **If any quoted copy can't be staged, stop:** mark the row `failed`, delete what was staged, `/end(none)`; nothing was submitted. A resend that rewrites `held/` after staging doesn't matter: the staged snapshot is what's delivered.
- **`/end` is idempotent per `settlement_id` (R6-06):** it takes the journal's quoted ids and marks exactly those released, whatever has happened to `held` meanwhile; `hold()` never drops an id that is in the current lock; `/end` with an unknown or mismatched `settlement_id` does nothing. Release jobs are built from `release_items`, never from what `/end` returns (red team 2, E).
- **The live flow never marks a submitted payment failed.** Once any facilitator has been given the payment, only the reconciler can mark it `failed`, after `validBefore` by block time: a facilitator can still broadcast late (red team 2, G). *The interim code from Round 7 (R6-05) reopens a token when the chain says "unused" right away; journal step 1 replaces that.* `pending → finishing` is a single compare-and-set when settlement is confirmed, and every step after it is idempotent, so the reconciler can re-run the whole finish after a crash.
- **The lock (C2):** a lock tagged with a `settlement_id` is released only by `/end(settlement_id, …)`, from the pay flow or the reconciler; it has no timeout. (Locks set by older code, untagged, keep the 120 s timeout.) The reconciler can always decide within one run after `validBefore` (at most 300 s), so the worst case is about 20 minutes of "payment in progress" after a crash.

## Per-message lifecycle

```mermaid
stateDiagram-v2
    [*] --> releasing: settled (items written)
    releasing --> sending: claim (new lease_id)
    sending --> sending: reclaim after lease expiry (new lease_id)
    sending --> delivered: send accepted
    sending --> releasing: transient failure (lease released, queue retry)
    sending --> refund_pending: permanent failure, possible_delivery not set
    sending --> review: permanent failure, possible_delivery set
    releasing --> stalled: queue retries exhausted (DLQ)
    sending --> stalled: lease expired, queue gave up (DLQ)
    stalled --> releasing: transient, before the deadline (next_attempt_at)
    stalled --> refund_pending: permanent or past deadline, possible_delivery not set
    stalled --> review: permanent or past deadline, possible_delivery set
    releasing --> refund_pending: reconciler, past deadline (possible_delivery not set)
    releasing --> review: reconciler, past deadline (possible_delivery set)
    [*] --> refund_pending: late execution of a failed authorization (refund-only items)
    refund_pending --> releasing: operator redelivers (not refund-only items)
    refund_pending --> review: risk check fails at window end
    refund_pending --> refunding: window over, checks and preconditions pass
    review --> releasing: operator redelivers
    review --> refunding: operator decides refund, or risk review at its cap (float only)
    refunding --> refunded: refund confirmed on-chain
    refunding --> unrefundable: the token contract refuses the payee
    unrefundable --> [*]: operator resolves outside the protocol
    delivered --> [*]
    refunded --> [*]
```

A send that completes late may also record `delivered` from `releasing`, `stalled`, `refund_pending` or `review` (see the transition rules); those edges are left out of the diagram for legibility.

| State | Meaning | Copy in `paid/` |
|---|---|---|
| `releasing` | Paid; a release job is queued | Kept |
| `sending` | A consumer holds the row (`lease_until`, 2 min) and is sending | Kept |
| `stalled` | The queue gave up; the DLQ consumer decides | Kept |
| `refund_pending` | Stopped trying; refund scheduled for `refund_after`. Still deliverable | Kept |
| `review` | `risk`: a risk check stopped the automatic refund, until `review_until` (set each time the row enters review). `possible_delivery`: an earlier send may have arrived; operator only, no timeout | Kept |
| `refunding` | Being refunded; will not be delivered | **Deleted before the refund is submitted** |
| `delivered` | Sent (forward) or staged (API mode) | Deleted after the state is written |
| `refunded` | Refund confirmed on-chain | Gone |
| `unrefundable` | The token contract refuses transfers to the payer (issuer blocklist); only an operator resolves it | Gone |

**Transitions are compare-and-set** (`UPDATE … SET state = ? WHERE … AND state IN (…)`), so concurrent actors can't both win:

- **Claiming** is from `releasing`, or from `sending` whose lease has expired (a consumer crashed mid-send; red team C1), and writes a fresh `lease_id`. **Every later compare-and-set from `sending` includes that `lease_id`** (fencing): a slow holder whose lease has expired can't overwrite a newer holder's work (Round 9). One exception: a holder whose send was accepted and whose fenced `delivered` CAS fails retries it unfenced, from any allowed source state, because a delivery must always be recorded. A reconciler or DLQ action skips rows with a live lease, so a slow send is never mistaken for a lost job (R6-21), and treats an expired-lease `sending` row like `releasing`.
- **`delivered` may be written from `releasing`, `sending`, `stalled`, `refund_pending` and `review`** (a send that completes while the row has moved on still records `delivered`, and the scheduled refund is cancelled). Never from `refunding`, `refunded` or `unrefundable`; a CAS that fails there raises an alert.
- **Entering `refunding`** requires that a facilitator answers its health check and the refund wallet's on-chain balance covers the amount (R6-21); otherwise the row stays where it was, still deliverable, and the reconciler tries again. The CAS into `refunding` comes first; then the copy is deleted and the DO forgets the id (C3); then the refund is submitted. Both follow-up steps are idempotent, and the reconciler re-runs them before any resubmission, so a crash between them is repaired.
- **A possible delivery is never refunded automatically.** Two flags:
  - `outcome_unknown` is set just before each send and cleared only when this send's outcome is known **for certain**: the send was accepted, or it was refused with a listed validation or policy error (destination not allowed or unverified, invalid headers, content too large), which the platform raises before anything is sent. A timeout, a 5xx, a network error or anything unclassified leaves it set, because the message may have gone out (Round 9, High 1).
  - `possible_delivery` is **sticky**: it is set whenever a claim finds `outcome_unknown` still set from an earlier attempt, and only an operator decision clears it. Every route to `refund_pending` (consumer, DLQ, reconciler) checks it, and a row with it set goes to `review` with `review_reason = possible_delivery` instead (Round 9, Critical 1). Such a review never times out into a refund: the operator decides (deliver or refund), and its alert escalates daily. An operator redelivery that then fails permanently returns to review, not to an automatic refund.

  **One predicate guards every route to a refund.** `may_have_arrived = possible_delivery OR outcome_unknown`. Any actor that moves a row towards a refund (consumer, DLQ, reconciler step 3, anything added later) evaluates it on the row it is updating, inside the same compare-and-set: if true, the row goes to `review` (`possible_delivery`) and `possible_delivery` is set; only if false may it go to `refund_pending`. A row's `outcome_unknown` therefore protects it even when no consumer ever claims it again: a timed-out last attempt, or a crash on the last queue try (Round 9 final check, Critical).

  `possible_delivery` is cleared only by an operator **refund** decision (Clear) or by a recorded delivery. An operator *redelivery* does not clear it, so a redelivery that fails permanently returns to review.

  Ordinary outage failures leave neither flag set, because their outcome is known, so they're refunded normally.

## Timing

| Clock | Default | Meaning |
|---|---|---|
| Delivery deadline | 24 h after payment | How long we keep trying to deliver. Delivery normally takes seconds (H4: 5.5 s) |
| Refund window | 72 h after the refund is scheduled | How long a scheduled refund waits. Room to fix the cause and deliver instead, and to stop a refund pattern that looks like an attack or a bug |
| Review cap | 7 days in review | Review delays; at the cap the refund is paid if the float allows |

The longest automatic path from payment to an outcome is therefore about 11 days. An item still open after 14 days (a redelivery, a review waiting for float, a possible delivery waiting for the operator) raises an alert; its copy is kept until the item ends.

## Release consumer

Jobs carry `{settlement_id, message_key}`; the consumer reads the row (which stores the `token`, needed for the marker and the rewrite) and the copy at `paid/<settlement_id>/<key>.eml`.

1. Claim the row (`releasing`, or `sending` with an expired lease → `sending`, new `lease_id`, lease 2 min). If `outcome_unknown` is already set, set `possible_delivery`. Then set `outcome_unknown`. A row in any other state: ack and stop (this makes queue redelivery harmless, as seen in H6).
2. Resolve the destination **now**, from `DIR_DB` (R6-15): a domain's delivery change while mail is held or paid is respected. API-mode domains are staged with the filter's message shape and no rewrite (R6-26). In API mode `delivered` means handed to `DELIVER_QUEUE`; from there the storage project's consumer owns delivery and must accept a message idempotently (by `rawKey`). That is the boundary of this rule.
3. Send (forward: the rewritten copy through `send_email`, carrying the hold-time verdict headers, R6-08).
4. On success: write the `released/` marker (with the `settlement_id`), set `delivered` (CAS with the `lease_id`), then delete the copy. A copy found missing **with** a `released/` marker naming this row's `settlement_id` means an earlier attempt of this item sent it: CAS to `delivered`. A marker naming another settlement means the message was delivered under a different payment; this item is not delivered and goes the refund route. If the Worker dies between the send and the state change, the expired lease lets a retry send again: a duplicate, accepted (the destination can deduplicate on `X-Original-Message-ID`); if that retry fails permanently, the row goes to `review` (`possible_delivery`), never to an automatic refund. Emit a neutral `delivered_paid` feedback event carrying the sender's identity keys (R6-11).
5. On failure: classify, record, release the lease (back to `releasing`). Permanent → `refund_pending` at once, or `review` if `may_have_arrived` (after this attempt's own outcome is recorded); transient or unknown → the queue retries (60 s apart, 20 tries).

| Class | Examples | Action |
|---|---|---|
| Permanent | Destination not allowed or unverified, `invalid headers set` and other validation errors, content too large, copy missing (and no `released/` marker), unknown delivery mode | Schedule refund (`refund_pending`), or `review` if `may_have_arrived`; alert |
| Transient | Rate limit, Cloudflare internal error, network failure, temporary delivery failure (timeouts and 5xx leave `outcome_unknown` set) | Retry; after the queue gives up, the DLQ requeues until the deadline |
| Unknown | Anything not recognized | As transient; the deadline still bounds it |

A permanent failure caused by our own bug (like H4's headers) still schedules a refund. The alert tells the operator to fix it, and the refund window is the time to fix it and redeliver instead.

## Dead-letter queue

`edge-mail-release-dlq` is the release queue's dead-letter queue. Its consumer sets the row `stalled` (from `releasing`, or `sending` with an expired lease), then: transient and before the deadline → increment `dlq_rounds`, set `next_attempt_at` (1 h for the first round, then every 4 h), CAS `stalled → releasing` and requeue with that delay; permanent, or past the deadline → `refund_pending`, or `review` if `may_have_arrived`; and an alert. A legacy job (old format, no row) that reaches the DLQ only raises an alert.

## Refund

- **Wallet:** a separate refund wallet holding a float; key in a Worker secret (`REFUND_WALLET_KEY`), one per network. The receiving wallet's key never reaches a Worker. A stolen refund key loses at most the float.
- **Mechanism:** sign `transferWithAuthorization` (refund wallet → payer, `price_musd` in the asset's units, `validBefore` = now + 1 hour) and settle it through the facilitators with failover, `payTo` = payer. The facilitator pays the gas (spike above). A resubmission re-sends the *same* signed authorization while it is valid; once its `validBefore` has passed unused (by block time), the same wallet signs again with the same nonce.
- **Key rotation:** a retired refund key is kept until no row in `refunding` names its address as `refund_from`. A refund is never re-signed by a different wallet while a previous authorization could still execute (Round 9, Medium 4).
- **Nonce (exactly once):** `refund_nonce = keccak256("ECONFRI-refund\0" ‖ settlement_id (32 bytes) ‖ message_key (16 bytes))`. The contract accepts it once. A crash anywhere is recovered by reading `authorizationState(refund_wallet, refund_nonce)`.
- **Order:** preconditions → CAS to `refunding`, recording `refund_from` (the refund wallet's address now; checks always use it, so rotating the refund key can't make an issued refund look unused, red team 2, H) → delete the copy → DO `/forget` the id (C3, so a later resend is a new message, challenged and payable again) → submit → on confirmation `refunded`. The reconciler re-runs the delete and `/forget` before any resubmission.
- **Amount and network:** the message's `price_musd`, on the settlement's `network` and `asset` (R6-14). Never across networks: a testnet payment is never refunded on mainnet.
- **Partial:** only the messages that failed are refunded (owner).
- **Exceptions that need a person** (each alerted):
  - the token contract refuses transfers to the payer (an issuer blocklist, detected with the contract's blocklist view, e.g. USDC `isBlacklisted(payer)`, before submitting): `unrefundable`, resolved outside the protocol;
  - a permanent failure after an earlier send with an unknown outcome: `review` with `possible_delivery` (above), no timeout.

  These are the only paths where the rule can't be met automatically, and neither can be caused by the payer after paying.

## Risk controls

Every parameter is in operator configuration (KV `CONFIG`, key `pay-config:v1`, validated like the filter's config; a bad config keeps the last good one, R6-23). Defaults are for bootstrap; velocity limits switch to observed baselines after 7 days of data (owner: risk-evaluated and variable, never fixed arbitrary values).

**Measured** (from `settlements` and `release_items`, trailing windows): failure rate (to `refund_pending` ÷ paid), refund velocity per hour and day against expected (baseline rate × value paid), concentration (per payer, per destination, per recipient domain), liability (`refund_pending` + `review` + `refunding`), float (on-chain balance) and runway (float ÷ liability).

```mermaid
flowchart TD
    A[refund window over] --> X{amount ≤ per-refund max?}
    X -->|no| R
    X -->|yes| M{amount ≤ micro threshold?}
    M -->|yes| B{breaker tripped for this scope?}
    M -->|no| V{velocity, concentration, liquidity pass?}
    V -->|yes| B
    V -->|no| R[review + alert]
    B -->|no| P[refunding]
    B -->|yes| R
    R -->|operator clears| P
    R -->|risk review cap reached, float ≥ amount| P
    R -->|operator redelivers| D[releasing]
```

- **Micro refunds** (≤ 0.01 USD, the normal case) are automated; only the breaker can stop them.
- **Larger refunds** also pass: the slice budget `max(floor, surge × expected)` per hour and day; concentration limits, keyed by the **policy domain** when a sending service paid (so one service paying for many users isn't treated as one person, R6-21) and by payer otherwise; liquidity (float after paying ≥ liability + reserve).
- **The circuit breaker is scoped** by (destination, error class) (R6-21): one tenant's unverified destination stops only its own refunds. A global trip happens only when liability exceeds the float. A sudden wave of failures is more likely our own bug than real need.
- **At the review cap** a `risk` review is paid with only the float check: the breaker and velocity checks no longer apply (R6-21). A `possible_delivery` review has no cap. If the float can't cover it, the item stays in `review`, the alert escalates, and the operator must top up: the debt stands; it is never written off.

| Parameter | Default | Why |
|---|---|---|
| `delivery_deadline_hours` | 24 | Delivery is normally seconds; a day covers outages |
| `refund_delay_hours` | 72 | Comparable to card refunds; time to fix and deliver instead |
| `review_cap_days` | 7 | Review delays; it can't withhold |
| `micro_refund_max_musd` | 10 000 (0.01 USD) | Sub-cent and cent refunds are automated |
| `per_refund_max_musd` | 1 000 000 (1 USD) | Larger refunds always go to review. Matches the direct-payment cap; a sending service could pay more, and its refunds then get a person's look |
| `slice_surge` | 3 | Up to three times the expected refunds per slice pass automatically |
| `slice_floor_musd` (hour, day) | 100 000 / 1 000 000 | Low early volume doesn't block every refund |
| `per_payer_auto_per_day` | 5 (per policy domain for services: 500) | More goes to review |
| `breaker_failure_ratio` | 5 × baseline (at least 5 %) over ≥ 20 messages in 1 h, per scope | A failure wave is probably a bug |
| `float_target` | p95 daily refund value × (refund window in days + 1) × 2, with a bootstrap minimum of 5 USD-equivalent (R6-21) | A full window of bad-day refunds, twice over |
| `float_reserve` | 10 % of target | Kept back from liquidity checks |

## Reconciler (pay Worker cron, every 15 minutes)

1. **`pending` settlements older than 5 minutes:** fetch the latest block (number and timestamp), then read `authorizationState(payer, nonce)` **at that block number**, so the state and the time come from the same block even behind a load-balanced RPC (Round 9, Medium 5). Used → CAS to `finishing` and continue at step 2 (messages late, never lost; the payer isn't charged again). Unused, and the **block's** timestamp is past `validBefore` plus 60 s → it can never execute: `failed`, delete staged copies, `/end(none)`. Otherwise wait. Judging by the node's block time, not the Worker's clock, stops a lagging node from turning a mined payment into a "failed" one (red team H2).
2. **`finishing` settlements older than 5 minutes:** re-run the idempotent finish (items, `/end`, jobs) and mark `released`.
3. **Lost jobs:** rows in `releasing`, `stalled`, or `sending` with an expired lease, past `max(updated_at, next_attempt_at)` + 30 minutes (so the DLQ's 1 h and 4 h back-off is respected; Round 9, Medium 1): past the deadline → `refund_pending`, or `review` if `may_have_arrived`; before it → CAS the row to `releasing` (from `stalled`, or `sending` with an expired lease) and requeue (Round 9 final check, Medium 1).
4. **`refund_pending` past `refund_after`:** the risk decision. `risk` reviews past `review_until`: pay with the float check only. `possible_delivery` reviews: escalate the alert daily.
5. **`refunding` rows:** re-run the copy delete and `/forget`, then read `authorizationState(refund_from, refund_nonce)`: used → `refunded`; unused → resubmit. A refused submission is re-read first (a nonce just used by an earlier submission is also refused); only when the asset's blocklist view says the payer is blocked does the row become `unrefundable` (Round 9 final check, Medium 2).
6. **`failed` settlements:** on every run, re-run `/end(settlement_id, none)` and delete staged copies (both idempotent), so a crash after the CAS to `failed` can't leave the token locked or copies behind (Round 9, Medium 2). Once, after `validBefore` plus a margin by block time: check `authorizationState(payer, nonce)`. If someone executed the signed authorization after all, create `release_items` rows from the settlement's `quoted` set directly in `refund_pending` (each with its own `refund_nonce` from its `message_key`), so the late payment is refunded through the normal, tracked path (Round 9, Medium 3). These items are **refund-only**: they have no copy, can't be redelivered, and their refund skips `/forget` (the message may have been delivered under another payment). The insert is idempotent (primary key), and the "checked" flag on the settlement is set only after it (Round 9 final check, High and Medium 4).
7. **Health:** recompute baselines, float target and runway; delete `paid/` copies of terminal rows and of `failed` settlements; alert on low float, a tripped breaker, a row in `refunding` for more than 24 hours, or **any open row older than 14 days**.

Every step reads the chain or replays idempotent work, so running it twice is harmless.

## Operator actions

Behind Cloudflare Access, on the pay Worker (`/admin/…`), each a single compare-and-set plus a job (R6-21):

- **Redeliver** an item in `refund_pending` or `review` (→ `releasing`; cancels the refund, sets a new delivery deadline of now + 24 h and clears `refund_after`, so the deadline doesn't send it straight back; leaves `possible_delivery` as it is; not offered for refund-only items);
- **Clear** an item in `review` (→ refund now, preconditions still apply; this is the operator decision that clears `possible_delivery`);
- **Reset** a breaker scope;
- **Status**: open items, liability, float and runway, breaker state, recent alerts.

## What the payer sees

No email. The pay page and its JSON are the only status channel:

- **Browser** (`GET /t/{token}`): per message, "Delivered", "Delivery delayed, retrying", "Couldn't be delivered: 0.000276 USDC will be refunded to 0xA1b2…C3d4 on <date>" (a review moves the date), or "Refunded" with the transaction.
- **Sending service** (JSON): the same per message (`state`, `refund_tx`). The reference agent polls it after paying.
- The `Token` DO keeps its state until every item of its settlements is finished: at `/end` its alarm moves to at least now + delivery deadline + refund window + review cap + 7 days, and when the alarm fires it checks `PAY_DB` for open items (the DO binds `PAY_DB`) before deleting anything. If the state is gone anyway, the page falls back to `release_items` by token (R6-21).

## Alerts

To the operator only, never the payer. Through a `send_email` binding restricted to `ALERT_TO` (a verified destination; `postmaster@<domain>` by default, the owner's address during development, kept outside the repo), digested hourly, and logged at error level. Because `send_email` can fail with the thing being reported, the status endpoint above is the second channel (R6-21): an external monitor can poll it.

Triggers: a permanent release failure; a refund to `review`; a breaker trip; low float or runway under one refund window; a reconciler finding (settled-but-unrecorded payment, lost job, stuck refund).

## Abuse check

| Attack | Why it fails |
|---|---|
| Refund and delivery both | The copy is deleted before a refund is submitted; `delivered` can't be written over `refunding`; and no route to a refund is taken while `may_have_arrived` holds |
| Make delivery fail to get money back | You get back what you paid, to where you paid from. No gain |
| Drain the float with refunds | Each refund needs a prior payment of at least its amount; the refund window, scoped velocity and concentration limits and the breaker bound the rate |
| Trip the breaker to block others' refunds | Breakers are scoped by destination and error class; a global trip needs liability above the float (R6-21) |
| Keep the money in review | Review only delays; the cap forces payment when the float allows, and an unpaid debt only escalates |
| Redirect a refund | The destination is the settled authorization's `from`. No field for another |
| Pay for messages held after the quote | The quoted set is fixed at `/begin` (R6-04, built); refunds are per item, never more than its price |
| Fake "claim your refund" email | No refund is ever announced or claimed by email (draft 11.6 f) |
| Double refund after a crash | Deterministic nonce: the contract accepts it once |

## Migration and deploy order

1. Create `PAY_DB` and its tables; copy `payment_receipts` into a read-only `legacy_receipts` table (they have no nonce, so they can't take part in refunds; they're kept for the record).
2. Deploy pay with the journal. Old-format jobs `{token, id}` still in the queue go through the legacy path (read `held/`, marker, delete) until the queue drains (about 20 minutes of retries); a legacy job that reaches the DLQ only raises an alert.
3. Settling locks set by old code have no journal row: they keep the 120 s timeout (R6-21, EVO-5).
4. Remove the legacy path after a day with no legacy jobs.

## Decisions

- **Owner, 2026-12-06:** a refund window (72 h default, like card refunds) before refunds pay; sub-cent refunds automated; limits risk-evaluated and variable with sensible defaults; alerts to `postmaster@<domain>` (owner's address in development); partial refunds.
- **Owner, 2026-12-07 (Round 7):** payment covers a quoted set; payment is reputation-neutral but attributable.
- **Round 8 (settled in design):** journal before `/begin`, with the quoted set; `settlement_id` = keccak(network ‖ asset ‖ payer ‖ nonce); stage paid copies before settlement, stop if staging fails; a `/begin`/`/end` lock tagged with the settlement; the `sending` lease and reclaim of expired leases; `outcome_unknown` (a possible delivery goes to an operator-only review, never an automatic refund); explicit source states for `delivered`; insert-only journal with every settlement transition a CAS from `pending`; the live flow never fails a submitted payment; refund order with idempotent repair; pay risk reviews at the review cap with the float check only, never write off; refund a failed authorization executed late; scoped breakers; concentration by policy domain; facilitators settle refunds (spike passed); the refund nonce derivation; `unrefundable`; redelivery resets the deadline; the DO alarm checks for open items; block-time judgement of `validBefore`; admin routes behind Access; legacy receipts kept read-only.

## Spike: the state machine, model-checked (2026-12-07)

Four review passes found a new interleaving bug each time (2, then 1, then 1, then 1 Critical), so the per-message state machine was written as pure code and checked by machine instead: `crates/core/src/recovery.rs`.

- **The model:** one `release_items` row (every state, both flags, leases with fencing), two consumer processes that can claim, send, record or crash at any step, send outcomes (accepted, refused, transient, timeout with or without arrival), lease expiry, the DLQ, the reconciler's lost-job step, the risk review, the refund steps, the issuer refusal, and operator redeliver and clear. Clocks (delivery deadline, refund window) advance only when no send is in flight, since a send never takes hours, and the DLQ and reconciler touch an expired lease only once its holder is gone.
- **The check:** a breadth-first search over every reachable state (thousands, bounded at three leases and one redelivery) asserts in each one that the message is never both arrived and refunded without an operator decision, that `delivered` is never recorded for a message that didn't arrive, that a paid refund never leaves the refund path, and that no non-terminal state is stuck.
- **Result:** the design as written passes.
- **The checker catches real bugs:** with the Round 9 Critical put back (the refund route checking only `possible_delivery`), it fails with the shortest sequence: a timed-out send that arrived, the deadline, the reconciler's refund. With lease fencing removed, it fails with a stale holder knocking a refunded row off the refund path.
- **Not modelled yet:** the settlement journal (`pending → finishing / failed`, staging, `/end`) and several items under one settlement. They are build step 1, and their tests extend the same explorer.

This module is what phase 9 runs: each method is one compare-and-set against D1.

## Build order

Phase 9, after phase 8 in the [validation plan](../proposal-validation/README.md#order). It gates production use on mainnet, not H5's single mainnet test.

0. ✅ The per-message state machine, model-checked (`core::recovery`).
1. `PAY_DB`, `settlements`, staging to `paid/`, idempotent `/end`, reconciler steps 1–2, with the settlement journal added to the model checker. This alone closes the unknown-settlement gap.
2. `release_items`, the `sending` lease, destination re-resolution, classification, the new job shape and the legacy path.
3. DLQ and its consumer; reconciler step 3.
4. Refund wallet, nonce derivation, `/forget`, the refund window; reconciler steps 4–5.
5. Risk controls (`pay-config:v1`, measurements, scoped breakers); reconciler step 6.
6. Payer status (page and JSON), admin routes, alerts.
7. Tests: unit tests in core for the state machine (every transition and every CAS guard), classification, the nonce derivation and the risk decision; live testnet tests R1–R6 in [proposal-validation](../proposal-validation/README.md#order).

## Resolved in rounds 5–8

| Id | Issue | Resolution |
|---|---|---|
| C1 | Paid copies within reach of unpaid-mail expiry | `paid/` prefix; Round 8: staged *before* settlement |
| C2 | Settling lock timeout could reopen a paid token | Lock released only by `/end` for journaled settlements |
| C3 | Refunded ids stayed in the duplicate set | `/forget` before the refund |
| C4–C6 | Topology, schema, pay-worker text | Updated in those concepts |
| R6-01 | Payment data in the reputation database | `PAY_DB` |
| R6-04, R6-05 | Unquoted messages released; failover hid a payment | Built in Round 7 (quoted set; chain check) |
| R6-06 | No recovery after `/end` | `finishing` state, idempotent `/end` |
| R6-14 | Rails mixed across networks | `network`, `asset`, `pay_to` everywhere; no cross-network refunds |
| R6-15, R6-26 | Stale destination; API-mode shape | Re-resolve at release; filter's stage shape |
| R6-21 | Twelve internal gaps | Folded into the sections above (lease, CAS rules, preconditions, review cap, scoped breakers, admin routes, status fallback, second alert channel, indexes, migration) |
| Round 9 final check | 1 Critical (DLQ and reconciler refunding a row whose last send timed out), 1 High (a marker from another settlement counted as delivery), 5 Medium, 3 Low | One predicate, `may_have_arrived`, guards every route to a refund; markers carry the `settlement_id`; step-6 items refund-only and idempotent; step 3 CASes to `releasing` before requeue; blocklist confirmed before `unrefundable`; redelivery doesn't clear `possible_delivery`; unfenced `delivered` fallback |
| Round 9 verification | 1 Critical (the possible-delivery flag cleared by a later transient error), 1 High ("definite error" undefined), 6 Medium, 4 Low | Sticky `possible_delivery`; `outcome_unknown` cleared only on success or a listed pre-send refusal; `next_attempt_at`; failed-settlement cleanup every run; late-executed payment refunded via items; refund `validBefore`, same-signature resubmission and key retention; block-pinned chain reads; `lease_id` fencing; complete state diagram; missing-copy-with-marker → delivered |
| Round 8 red team, second pass | 1 Critical (a possible delivery refunded at the review cap), 1 High (a retried request overwriting a settled row), 6 Medium, 4 Low | `review_reason` (possible-delivery reviews never time out), `outcome_unknown` instead of attempted, insert-only journal with CAS from `pending`, the live flow never fails a submitted payment, late execution of a failed authorization refunded, `/end` from the journal's quoted ids, retry horizon and `dlq_rounds`, blocklist view and `refund_from`, no lifecycle rule on `paid/`, explicit `delivered` sources, canonical `settlement_id` |
| Round 8 red team | 2 Critical (a crashed `sending` row stranded; a non-unique settlement key), 3 High (a delivered message refunded after a crash; a lagging node failing a mined payment; no recovery source for the quoted set and lock), 8 Medium, 4 Low | `settlement_id`, lease reclaim, `attempted_at` → review, block-time `validBefore`, journal-first with the quoted set and a tagged lock, staging failure stops, single CAS to `finishing`, repairable refund order, `unrefundable`, DLQ CAS, token stored on items, DO alarm checks open items, deadline reset on redelivery, legacy receipts read-only, per-refund max in the flow |

## Relationships
- Part of: [pay-worker](../pay-worker/README.md) (runs in the pay Worker, uses the `Token` DO)
- Depends on: [d1-schema](../d1-schema/README.md) (`PAY_DB`), [worker-topology](../worker-topology/README.md) (DLQ, cron, `ALERT_MAIL`, `PAY_DB`, `DIR_DB` on pay, Access), [delivery](../delivery/README.md) (the release paths)
- Constrains: [challenge-flow](../challenge-flow/README.md) (paid copies leave `held/`); the Internet-Draft 6.3, 7.1, 11.6 (done in phase 8)
- Validated by: [proposal-validation](../proposal-validation/README.md) phase 9 tests R1–R6
