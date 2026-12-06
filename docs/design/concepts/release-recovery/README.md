# release-recovery

**Level**: 🔧 Plumbing · **Complexity**: 🟧 Complex · **Status**: 🟠 Evolving (Round 5, design only, not built) · **Phase**: 9 · **Last Updated**: 2026-12-07

Dead-letter queue, settlement reconciliation and refunds for the [pay-worker](../pay-worker/README.md). Introduced in Round 4 with the owner's decisions; integrated in Round 5, which resolved conflicts C1–C6 (see [Round 5 integration](#round-5-integration)).

## Why

H4 found it: the first release failed every retry ("invalid headers set"), so the sender had paid and nothing was delivered. A wrong header can be fixed in code, but the same outcome follows from things that can't: a forward destination whose verification was removed, Cloudflare refusing a message (size, content), a held copy deleted early, an outage longer than the retries. H5 found a second gap: a settlement whose outcome is unknown (the facilitator timed out after broadcasting) currently reopens the token, though the money may have moved.

Before mainnet, one rule must hold:

> **Every settled payment ends, for each message it paid for, in exactly one of: delivered, or refunded to the address that paid.**

Nothing else is acceptable: not "paid and lost", not "paid twice", not "refunded and delivered".

## Principles

- **Refunds are triggered only by our own failure to deliver.** There is no refund request, dispute form or support address. A refund needs no input from anyone, so it can't be phished, and it doesn't create a "claim your refund" message for fraudsters to copy. The no-payment-emails rule extends to refunds: no ECONFRI refund ever arrives as an email.
- **A refund goes only to the address that paid** (the EIP-3009 `from` of the settled authorization), never to an address given later.
- **Refunds are x402-style token transfers, like payments.** No cards, no bank rails.
- **The chain is the source of truth for money.** USDC's `authorizationState(authorizer, nonce)` (EIP-3009, checked on the Base Sepolia contract) tells us exactly whether a payment or a refund happened. Recovery never guesses.
- **Exactly once by construction, not by care.** Every refund's nonce is derived from what it refunds, so the contract itself rejects a second refund.
- **Favour the payer when in doubt.** If we can't tell whether a release reached the destination, a refund is preferred to keeping the money. A rare duplicate delivery is preferred to a lost message.

## Per-message lifecycle after payment

Today the `Token` Durable Object forgets a message once its payment releases it, except for its Message-ID hash (used to drop resends). After payment, the lifecycle moves to a journal in D1, which the cron can scan; Durable Objects can't be listed.

**Where the copy lives (C1):** when a payment settles, each paid copy moves from `held/<token>/<key>.eml` to `paid/<settlement>/<key>.eml`. `held/` is for unpaid mail: the filter's expiry cron deletes it at the hold TTL (72 h), and the R2 lifecycle deletes it at 7 days. A paid copy can need up to about 11 days (24 h delivery deadline + 72 h refund window + 7 days review), so it must be out of reach of both. `paid/` has its own R2 lifecycle backstop of 14 days. The 7-day hard cap in [challenge-flow](../challenge-flow/README.md) still applies to unpaid mail: it exists so spam that never pays doesn't cost storage, and paid mail is owed an outcome.

```mermaid
stateDiagram-v2
    [*] --> releasing: payment settled
    releasing --> delivered: send accepted
    releasing --> releasing: transient failure (queue retry, 60 s)
    releasing --> stalled: retries exhausted (DLQ)
    stalled --> releasing: transient, before the delivery deadline (requeue)
    releasing --> refund_pending: permanent failure
    stalled --> refund_pending: permanent, or delivery deadline passed
    refund_pending --> delivered: fixed and delivered within the window (refund cancelled)
    refund_pending --> review: risk check fails
    review --> refund_pending: operator clears it, or review cap reached
    review --> delivered: operator fixes and delivers
    refund_pending --> refunding: refund window over, risk check passes
    refunding --> refunded: refund confirmed on-chain
    refunding --> refunding: refund failed (retry, alert)
    delivered --> [*]
    refunded --> [*]
```

| State | Meaning | Held copy |
|---|---|---|
| `releasing` | Paid; a release job is queued or running | Kept |
| `stalled` | The queue gave up; the DLQ consumer is deciding | Kept |
| `refund_pending` | We've stopped trying, and a refund is scheduled for `refund_after`. Still deliverable if the cause is fixed in time, which cancels the refund | Kept |
| `review` | A risk check stopped the automatic refund; waiting for the operator, up to the review cap | Kept |
| `delivered` | Cloudflare accepted the send (or it was staged in API mode) | Deleted |
| `refunding` | The refund is being paid; the message will not be delivered | **Deleted before the refund is submitted**, so it can never also be delivered |
| `refunded` | The refund transfer is confirmed on-chain | Gone |

The moves out of `refund_pending` and `review` are compare-and-set updates in D1 (`UPDATE … WHERE state = 'refund_pending'`). Delivery and refund race for the same row, and only one can win.

### Timing: delivery deadline, then a refund window

Two separate clocks:

- **Delivery deadline** (default 24 h after payment): how long we keep trying to deliver. A sender who paid expects delivery in seconds (H4: 5.5 s), so a day of retries is generous.
- **Refund window** (default 72 h after the refund is scheduled): how long a scheduled refund waits before it's paid. Card refunds take 3–4 business days, and payers accept that; a refund that pays out instantly is an instant target. The window gives risk protection:
  - the operator can fix the cause (a bug like H4's headers, an unverified destination) and deliver instead, which cancels the refund;
  - a refund pattern that looks like an attack, or like our own bug, can be stopped before any money moves;
  - the payout rate is bounded whatever happens upstream.

**Review can delay, never deny.** A refund in `review` must still end delivered or refunded. Once the review cap (default 7 days) passes, it goes back to `refund_pending` and pays. There is no outcome where we keep the money and don't deliver. A payer only ever gets back what they paid, to the address that paid, so the risk being managed is ours (bugs, float liquidity, a stolen refund key), not the payer's.

## Components

```mermaid
flowchart LR
    P[POST /t/token/pay] -->|1 write-ahead| S[(settlements)]
    P -->|2 facilitator settle| F[facilitator]
    P -->|3 per message| R[(release_items)]
    P -->|4 jobs| Q[edge-mail-release]
    Q -->|consumer| W[release]
    W -->|ok| R
    Q -->|20 retries exhausted| D[edge-mail-release-dlq]
    D -->|consumer: classify| C{transient and before deadline?}
    C -->|yes| Q
    C -->|no| X[refund]
    X -->|EIP-3009 from refund wallet via facilitator| F
    X --> R
    K[cron, 15 min: reconciler] --> S
    K --> R
    K -->|authorizationState| CH[(chain)]
    X -.->|alert| O[operator]
```

### 1. Settlement journal (write-ahead)

New D1 table `settlements` (REP_DB), replacing `payment_receipts`. A row is written **before** `/settle` is called, with `state = 'pending'` and the authorization's `from`, `nonce`, `amount`, `validBefore`. After `/settle`:

- success → `settled`, with the transaction hash;
- a definite failure (the facilitator says it didn't broadcast) → `failed`;
- no answer or a timeout → left `pending` for the reconciler.

This closes the H5 gap: today an unknown outcome reopens the token, and if money did move, the sender could be charged again on a second attempt. With the journal, the token stays locked (`settling`) until the reconciler decides.

**Settlement lock (C2):** the built `Token` DO releases its settling lock after `SETTLE_TIMEOUT_SECS` (120 s). For a journaled settlement, that timeout goes: the lock is released only by `/end`, from the pay flow or from the reconciler. The reconciler can always decide on its next run (every 15 minutes), because after the authorization's `validBefore` (at most 300 s after signing) it can never settle. The worst case is a token locked for about 20 minutes after a crash, and the page says "payment in progress" meanwhile.

### 2. Release items

New D1 table `release_items`, one row per message per settlement:

| Column | |
|---|---|
| `settlement_nonce`, `token_hash`, `message_key` | Primary key; the copy is `paid/<settlement_nonce>/<message_key>.eml` |
| `price_musd` | That message's share of the payment, so a partial failure is refunded exactly |
| `state` | `releasing`, `stalled`, `refund_pending`, `review`, `delivered`, `refunding`, `refunded` |
| `refund_after` | When a scheduled refund may be paid: the end of its refund window |
| `attempts`, `last_error`, `error_class` | From the release consumer |
| `deadline` | `paid_at + 24 h` |
| `delivered_at`, `refund_nonce`, `refund_tx`, `refunded_at` | |

The `Token` Durable Object's `Payment` keeps the released ids for resend deduplication, unchanged. `release_items` is the record of what happened to each one.

### 3. Release consumer (changed)

- Before sending, it checks the row: if it's `delivered` or `refunding`, it acks and does nothing. A send from `refund_pending` or `review` (an operator redelivering) first moves the row to `releasing` with a compare-and-set, which cancels the refund. That makes queue redelivery (at least once, seen in H6) harmless.
- After a send is accepted, the row becomes `delivered` **before** the held copy is deleted. If the Worker dies between the send and the update, a retry finds the copy and sends again. That is the one remaining duplicate window. It's accepted, and the destination can deduplicate on `X-Original-Message-ID`.
- Each failure is classified (below) and written to the row. A **permanent** failure goes straight to `refund_pending` without using up the retries.

### 4. Dead-letter queue

`edge-mail-release-dlq`, set as `dead_letter_queue` on the release consumer (20 tries, 60 s apart, so about 20 minutes). Its consumer, also in the pay Worker:

- marks the row `stalled`;
- **transient** and before the deadline: requeues with a longer delay (1 h, then 4 h), so a Cloudflare outage doesn't cause a refund;
- **permanent**, or past the delivery deadline: moves to `refund_pending` (the refund window starts) and alerts the operator.

| Class | Examples | Action |
|---|---|---|
| Permanent | Destination not allowed or unverified, `invalid headers set` and other validation errors, content too large, held copy missing, unknown delivery mode | Refund now, alert |
| Transient | Rate limit, Cloudflare internal error, network failure, temporary delivery failure | Retry until the deadline, then refund |
| Unknown | Anything not recognized | Treated as transient, so it is retried; the deadline still bounds it |

A permanent failure caused by our own bug (like H4's headers) still refunds. The alert tells the operator to fix it; the payer isn't kept waiting for the fix.

### 5. Refund

**Wallet:** a separate **refund wallet**, not the receiving wallet. Its key is a Worker secret (`REFUND_WALLET_KEY`), holding a small float that the operator tops up. The receiving wallet's key never reaches the Worker. If the refund key leaks, the loss is limited to the float.

**Mechanism:** the refund is an x402 payment in reverse. The Worker signs an EIP-3009 `transferWithAuthorization` from the refund wallet to the payer, and submits it to the same facilitators' `/settle` (with failover), with `payTo` set to the payer. The facilitator pays the gas, as it does for payments, so the refund wallet needs no ETH.

**Assumption to check first when building:** public facilitators settle an authorization whatever its `payTo` (they have no reason to restrict it, but this hasn't been tested). If one does restrict it, the fallback is to submit `transferWithAuthorization` ourselves from a gas wallet holding a little ETH.

**Exactly once:** the refund's EIP-3009 nonce is `keccak256("ECONFRI-refund" | settlement_nonce | message_key)`. A second refund for the same message reuses that nonce and is rejected by the USDC contract. A crash at any point is recovered by asking the chain (`authorizationState(refund_wallet, refund_nonce)`), never by re-deciding.

**Deduplication after a refund (C3):** the `Token` DO keeps released Message-ID hashes so a resend is accepted and dropped. A refunded message must not stay in that set: if the sender resends it after the refund, it would be dropped silently. So the refund step calls the DO's `POST /forget` with the refunded ids before the refund is submitted. A resend is then a new message: challenged again, and payable again. Only delivered ids stay.

**Amount:** the message's `price_musd`. When one payment released several messages and only some failed, only those are refunded.

**Limits:** set by the risk controls below, not fixed amounts. A refund that a limit stops waits in `review` and alerts; it's never dropped.

**Fees:** the facilitator pays the gas. On mainnet the operator might pay a facilitator fee per refund. Refunds are rare (only our failures), so that is an operating cost, not a design concern.

### 6. Risk controls

Refund limits are risk-evaluated and change with what the system observes. Fixed caps chosen up front would be wrong in both directions: too tight once volume grows, or too loose while it's small. Every parameter has a sensible default for the start, when there's no history, and lives in operator configuration (KV `CONFIG`, key `pay-config:v1`, validated like the filter's `config:v1`). That way it can be tuned without a deploy, and the defaults can be replaced by observed baselines.

**What's measured** (from `settlements` and `release_items`, over trailing windows):

| Signal | Meaning |
|---|---|
| Failure rate | Messages moved to `refund_pending` ÷ messages paid for. The baseline is the trailing 7 days |
| Refund velocity | Refund value scheduled and paid per time slice (hour, day), against the expected value: baseline failure rate × value paid in that slice |
| Concentration | Refunds per payer, per recipient domain and per forward destination, per day |
| Liability | The sum of `refund_pending`, `review` and `refunding`: what we owe |
| Float | The refund wallet's balance (read on-chain), and its runway: float ÷ liability |

**How a scheduled refund is decided** when its window ends:

```mermaid
flowchart TD
    A[refund window over] --> M{amount ≤ micro threshold?}
    M -->|yes| B{circuit breaker tripped?}
    M -->|no| V{velocity, concentration and liquidity checks pass?}
    V -->|yes| B
    V -->|no| R[review + alert]
    B -->|no| P[pay refund]
    B -->|yes| R
    R -->|operator clears, or review cap| P
    R -->|operator delivers| D[delivered, refund cancelled]
```

- **Micro refunds** (default: up to 0.01 USD, the sub-cent prices ECONFRI normally charges) are automated: no velocity check, only the circuit breaker. They're the normal case, and a human looking at them would cost more than they're worth.
- **Larger refunds** must also pass:
  - the slice budget: `max(floor, surge × expected)`, per hour and per day;
  - the per-payer and per-destination concentration limits;
  - liquidity: after paying, the float still covers the remaining liability plus a reserve.
- **The circuit breaker** stops every automatic refund, micro ones included, and alerts. It trips when the failure rate over the last hour is far above baseline on enough volume, or when liability is more than the float. A sudden wave of failures is far more likely to be our own bug (H4) than a real need for refunds. Stopping is safe because the refund window and the review cap still guarantee each payer an outcome.

**Default values** (bootstrap only; each is configurable, and the velocity defaults give way to observed baselines once there are 7 days of data):

| Parameter | Default | Why |
|---|---|---|
| `delivery_deadline_hours` | 24 | Delivery is normally seconds; a day covers outages |
| `refund_delay_hours` | 72 | Comparable to card refunds; time to fix and deliver instead |
| `review_cap_days` | 7 | Review delays; it can't withhold |
| `micro_refund_max_musd` | 10 000 (0.01 USD) | Sub-cent and cent refunds are automated |
| `per_refund_max_musd` | 1 000 000 (1 USD) | Same as the direct-payment cap: nothing larger was paid directly |
| `slice_surge` | 3 | Up to three times the expected refunds per slice pass automatically |
| `slice_floor_musd` (hour, day) | 100 000 / 1 000 000 | So low early volume doesn't block every refund |
| `per_payer_auto_per_day` | 5 | More than that from one payer goes to review |
| `breaker_failure_ratio` | 5 × baseline (at least 5 %) over ≥ 20 messages in 1 h | A wave of failures is probably a bug |
| `float_target` | p95 daily refund value × (refund window in days + 1) × 2 | Covers a full window of refunds at a bad-day rate, twice over |
| `float_reserve` | 10 % of target | Kept back from liquidity checks |

**Key exposure:** the refund wallet holds only the float, sized as above. A stolen refund key bypasses the Worker's checks, so the float size is what bounds that loss. The receiving wallet's key never reaches the Worker.

### 7. Reconciler (cron, every 15 minutes, pay Worker)

1. **Pending settlements older than 5 minutes:** read `authorizationState(from, nonce)`.
   - Used: the payment happened. Mark it `settled` (the transaction hash comes from the transfer log or the facilitator), finish the token (`/end`), and create the release items and jobs. Messages are delivered late but never lost, and the sender isn't charged again.
   - Unused and `validBefore` has passed: it can never settle. Mark it `failed` and reopen the token.
   - Unused and still valid: wait.
2. **Release items still `releasing` or `stalled` past the delivery deadline:** these are lost queue jobs. Move them to `refund_pending`.
3. **`refund_pending` items whose window has ended:** run the risk decision (section 6) and pay, or send to `review`. Items in `review` past the review cap go back to paying.
4. **Items `refunding` with a submitted refund:** check `authorizationState(refund_wallet, refund_nonce)`; mark them `refunded` or resubmit.
5. **Health:** recompute the baselines, the float target and the runway; alert if the float is below target, if the breaker is tripped, or if any item has been `refunding` for more than 24 hours.

The reconciler only reads the chain and replays steps that are already idempotent, so running it twice is harmless.

## What the payer sees

There's no email. The pay page and its JSON are the status channel, as they already are for payment:

- **Browser** (`GET /t/{token}`): after payment, each message shows "Delivered", "Delivery delayed, retrying", "Couldn't be delivered: 0.000276 USDC will be refunded to 0xA1b2…C3d4 on <date>" (a review just moves the date), or "Refunded (transaction link)".
- **Sending service** (JSON): the same per message (`state`, `refund_tx`). The reference agent polls it after paying and reports to its user.

## Operator alerts

Alerts go to the operator, never to the payer. They are sent through a separate `send_email` binding, `ALERT_MAIL`, restricted to `ALERT_TO` (which must be a verified Email Routing destination), so a bug in alerting can't mail anyone else. They go at most once an hour as a digest, and are also logged at error level.
- **Default `ALERT_TO`:** `postmaster@<operator domain>`.
- **During planning, testing and development:** the owner's own address, set in `.env` and Worker configuration, never committed.

Triggers:
- any permanent release failure;
- any refund sent to `review`;
- the circuit breaker tripping;
- the float below target, or runway under one refund window;
- a reconciler finding (a settlement that happened without being recorded, or a lost job).

An operator alert is not a payment request: it goes to the operator's own address and asks no one to pay.

## Abuse check

| Attack | Why it fails |
|---|---|
| Get a refund while the message is also delivered | The held copy is deleted before the refund is submitted. A release job finds the row in `refunding` and stops |
| Make delivery fail on purpose to get money back | You only get back what you paid, to the address that paid. No gain. It costs us the gas only |
| Trigger many refunds to drain the float | A refund needs a settled payment from the same address first, and returns no more than it. Refunds wait out the refund window, velocity and concentration limits send surges to review, and the breaker stops everything on a failure wave |
| Take the money and keep it in review | Not possible: review only delays, and the review cap forces payment |
| Redirect a refund | The destination is the on-chain `from` of the settled authorization. There is no field for another one |
| Fake "your ECONFRI refund is ready" email | No refund is ever announced by email, and there's nothing to claim: refunds arrive in the payer's wallet unprompted. Draft 11.6 gains this sentence |
| Double refund after a crash | A deterministic nonce means the contract accepts it once |

## Round 5 integration

Conflicts found when this design was checked against the concepts and code it touches (analysis kept outside the repo, in `.agent.work/cds/`), and how each was resolved:

| # | With | Resolution |
|---|---|---|
| C1 | challenge-flow, the filter's expiry cron, R2 lifecycle on `held/` | Paid copies move to `paid/` (14-day backstop), out of reach of unpaid-mail expiry |
| C2 | `core::token` settling lock (120 s timeout, built) | For journaled settlements the lock is released only by `/end` (pay flow or reconciler) |
| C3 | `Token` DO deduplication | Refunded ids are forgotten before the refund, so a resend isn't silently dropped |
| C4 | [worker-topology](../worker-topology/README.md) | New queue, cron, secret, var and a restricted `ALERT_MAIL` binding added there |
| C5 | [d1-schema](../d1-schema/README.md) | `rep/0003`: `settlements` replaces `payment_receipts` (rows copied), plus `release_items` |
| C6 | [pay-worker](../pay-worker/README.md) | Its current "unknown outcome reopens" behaviour is marked as superseded by this design |

## Draft changes (phase 8)

- **6.3 (Token Consumption):** a receiver that accepts payment for a message it then can't deliver MUST refund that message's price to the address that paid, within a stated period, and MUST NOT both deliver and refund.
- **7.1 (States):** after `paid`, each message is `delivered` or `refunded`.
- **11.6:** refunds are never announced or claimed by email.

## Decisions (owner, 2026-12-06)

1. **Timing:** refunds aren't immediate. They wait out a refund window (default 72 h, like card refunds), which gives room for risk protection and for delivering instead.
2. **Limits:** sub-cent refunds are automated. Float and per-time-slice limits are risk-evaluated and variable, starting from the defaults above, not fixed arbitrary values.
3. **Alert address:** `postmaster@<domain>` by default; the owner's own address for planning, testing and development (kept outside the repo).
4. **Partial refunds:** only the messages that failed are refunded.

## Build order

Phase 9, after phase 8 in the [validation plan](../proposal-validation/README.md#order). It gates production use on mainnet, not H5's single 0.0001 USDC mainnet test.

1. Settlement journal (`rep/0003`), the settlement lock change (C2) and reconciler step 1. This also fixes the H5 unknown-outcome gap on its own.
2. Release items, the move to `paid/` (C1), consumer idempotency, error classification.
3. DLQ and its consumer.
4. Refund wallet, refund signing via the facilitator, `/forget` (C3), the refund window, reconciler steps 2–5.
5. Risk controls: `pay-config:v1`, the measurements, the decision flow and the breaker.
6. Status on the pay page and in the JSON; alerts.
7. Tests: unit tests for classification, the nonce derivation, the state transitions and the risk decision (core); live tests on testnet for an unverified destination (permanent → refund), a forced transient failure past a short test deadline, a delivery that succeeds inside the refund window (the refund is cancelled), a tripped breaker, and a killed Worker mid-settlement (the reconciler finishes it).

## Round 6–7 resolutions

From the Round 6 scenario validation (six perspectives, all concepts together; issue ids R6-nn in STATUS). **Built** = fixed in code in Round 7; the rest is design, built in the phase named.

- **R6-01.** The journal and release items live in `PAY_DB`, not REP_DB.
- **R6-04 / R6-05 (built in Round 7)** cover part of C2: the quoted set and the on-chain check before reporting failure. The reconciler still replaces the settlement timeout.
- **R6-06.** `/end` is idempotent per settlement nonce; a `finishing` journal state lasts until the jobs are queued (with `sendBatch`, after `release_items` are written), and the reconciler sweeps it.
- **R6-14.** Every settlement, item and refund records `network`, `asset`, `pay_to`; refund wallet, facilitators and chain reader are keyed by network; a rail cutover drains or coexists, never cross-refunds.
- **R6-21.** Past the review cap, pay without breaker or velocity checks (float ≥ amount only); enter `refunding` only after a facilitator health check and an on-chain float read; consumers claim rows with a lease (`sending`), and `delivered` wins from any state but `refunding`; the classification table schedules refunds (`refund_pending`), it doesn't refund at once; operator actions run through an Access-protected admin route; the pay flow moves copies to `paid/` before `/end` returns; the DO's cleanup waits for open items and the pay page falls back to `release_items`; a second alert channel beside `send_email`; concentration limits keyed by the policy domain when a service pays, and the breaker scoped by destination and error class; `rep/0003` gets a migrate-then-deploy order and a path for legacy jobs.

## Relationships
- Part of: [pay-worker](../pay-worker/README.md) (runs in the pay Worker, uses the `Token` DO)
- Depends on: [d1-schema](../d1-schema/README.md) (`settlements`, `release_items`), [worker-topology](../worker-topology/README.md) (DLQ, cron, secrets, `ALERT_MAIL`), [delivery](../delivery/README.md) (the release paths it retries)
- Constrains: [challenge-flow](../challenge-flow/README.md) (paid copies leave `held/`), the Internet-Draft 6.3, 7.1, 11.6 (phase 8)
- Validated by: [proposal-validation](../proposal-validation/README.md) phase 9 tests
