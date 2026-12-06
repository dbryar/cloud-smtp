# Economic Ingress Control for SMTP

### A Reputation-Weighted Payment Gate at RCPT TO

## 1. Problem Statement

SMTP is permissionless and sender-cost is near zero.
Spam persists because:

- **Marginal send cost approaches 0** -- botnet infrastructure delivers spam at $0.0001/message or less
- **Receiver bears all filtering cost** -- an externality ratio estimated at 100:1 (Rao & Reiley, 2012)
- Identity is cheap to rotate (IP churn, disposable domains, compromised infrastructure)

Traditional defenses (SPF, DKIM, DMARC, content filtering) are reactive and post-acceptance. They verify *identity* but not *intent*. A spammer with a valid DKIM signature from a domain they control passes all three checks.

This proposal introduces **economic friction at RCPT TO** -- but only after a sender has demonstrated bad behavior.

**Design principle:** First contact from an authenticated sender is always free. Abuse triggers economic consequences.

---

## 2. Core Concept

Every sender starts at **neutral reputation (50/100)**. The gate uses a trust score that also weighs authentication: a new sender passing SPF, DKIM and DMARC scores 62.5, so first contact is accepted with no gate, no payment, no friction. Partial authentication (SPF alone) scores about 46, a hundredth of a cent.

What happens next depends entirely on what the sender does with that opportunity.

### Trust Inputs

Five weighted signals produce a composite trust score:

| Signal | Weight | Source |
|--------|--------|--------|
| IP reputation | 20% | Connection IP score, DNSBL presence |
| Domain reputation | 25% | Sending domain historical score, DMARC policy |
| Authentication | 25% | SPF validity, DKIM verification |
| Sender history | 20% | Per-address score, message count, spam count |
| User override | 10% | Explicit allow/block by recipient |

This produces:

```
score in [0, 100]
```

Where:

- `score >= 50` -> accepted (no gate). Includes all unknown/first-contact senders.
- `score < 50` -> economic gate triggered. Payment required to attempt delivery.
- `score < 5` -> rejected outright. Economic gate cost is prohibitive.

### The First-Contact Flow

1. Unknown sender connects. Reputation = 50 (neutral). **Message accepted.**
2. Standard pipeline runs: SPF, DKIM, content filtering, delivery.
3. Outcome determines reputation trajectory:
   - Legitimate message, no complaints -> reputation inches above 50
   - Filtered as spam, or user marks as spam -> reputation drops below 50
   - Bulk message to many recipients, most filtered -> reputation craters
4. Next connection: if reputation < 50, the gate is up. Pay to try again.

This eliminates the first-contact problem entirely. Everyone gets a chance. What they do with it is on them.

---

## 3. Dynamic Cost Function

Cost applies **only when reputation < 50**. Above 50, cost is always zero.

```
price = max(1 µUSD, B * exp(k * (1 - score/T)))   where score < T
price = 0                                          where score >= T

B = 100 µUSD ($0.0001)   base price at the threshold
k = 9.21 (ln 10 000)     so the price at score 0 is 10 000 × B
T = 50                   gate threshold
```

Prices are held as whole micro-USD and never rounded to cents, so the gate is never free below the threshold. Cost increases **convex/exponentially** as reputation drops below the threshold:

| Reputation | Cost per Message | Context |
|------------|-----------------|---------|
| 50 | $0.00 | Neutral / first contact (free) |
| 45 | $0.00025 | Minor infraction |
| 30 | $0.0040 | Repeated bad behavior |
| 10 | $0.16 | Persistent abuse |
| 5 | $0.40 | Confirmed bad actor (reject floor) |
| 0 | $1.00 | Curve maximum (never offered: below the floor) |

The amount is deliberately small at the top. The barrier is the willingness to stop, pay and retry, which a legitimate sender does once and a bulk sender cannot do at scale. The cost to a spammer comes from the score falling fast (section 5) and from paying per recipient.

Key properties:

- The curve is convex -- each drop in reputation costs disproportionately more.
- At 50 the cost is exactly zero. The gate boundary is clean.
- Below the reject floor (default 5), messages are rejected outright. The cost is not calculated because no payment amount would be accepted.

---

## 4. Economic Gate Mechanics

### Above 50: No gate

Message accepted into the pipeline. Standard filtering applies.

### Below 50, above reject floor: Gate active

SMTP returns a temporary rejection at RCPT TO:

```
450 4.7.1 Sender verification required; visit https://mx.example.com/pay?token=a229...2303
```

If the sender (or a human behind them) follows the URL and pays:

- Grants **one** evaluation attempt for that specific sender/recipient/MTA combination
- Does **NOT** increase reputation
- Does **NOT** guarantee delivery
- Does **NOT** whitelist

If the sender doesn't follow the URL -- the message doesn't get through.

### After payment + re-send

- SPF checked
- DKIM verified
- Content filtering applied
- Reputation updated based on outcome

If the message is legitimate -> reputation recovers (slowly, linearly).
If the message is garbage -> reputation drops further -> next payment costs more.

### Below reject floor: Rejected

```
450 4.7.1 Sender verification required
```

No payment URL is provided. The cost would be prohibitive and the history warrants no further engagement. The temporary (450) code is used deliberately rather than permanent (550) to avoid giving the sender information about whether the mailbox exists.

### The Ratchet

Bad behavior below 50 triggers the convex penalty model:

- Each infraction at low reputation hits harder than the same at high reputation
- Recovery is slow (linear gain: +1 delivered, +2 read, +3 replied, +5 allowlisted)
- Loss is fast (convex: `baseDelta * exp(2 * (1 - score/100))`)
- A spammer who pays to send garbage pays exponentially more each time

---

## 5. Reputation Dynamics

### Asymmetric by Design

**Gain is linear.** Good outcomes produce fixed-size score increases:

| Outcome | Delta |
|---------|-------|
| Delivered | +1.0 |
| Read | +2.0 |
| Replied | +3.0 |
| Allowlisted | +5.0 |

**Loss is convex.** Bad outcomes produce score decreases that scale with current score -- low-reputation senders are punished more severely:

```
delta = baseDelta * exp(2 * (1 - score/100))
```

At score 80, a spam complaint costs ~1.5 points. At score 20, the same complaint costs ~7.4 points.

### Lazy Decay

Scores decay toward neutral (50) over time with an exponential half-life of 90 days:

```
decayed = 50 + (score - 50) * 0.5^(daysSinceUpdate / 90)
```

Critical constraint: **scores at or below 20 (bad actor floor) do NOT decay upward.** A confirmed bad actor does not rehabilitate through inactivity. They must actively send good messages to recover.

Dormant legitimate senders drift back toward first-contact status. This is intentional -- a sender who disappears for a year returns to neutral, not to a penalty box.

### Compaction

A weekly compaction job materializes lazy decay and prunes near-neutral scores (within 0.5 of 50) from the database. This prevents unbounded table growth from one-time senders.

---

## 6. Critical Design Constraints

### 1. First contact from an authenticated sender must always be free.

Unknown senders start at 50. No payment. No friction. Non-negotiable.

### 2. Payment must NOT increase reputation.

Payment grants an evaluation attempt. Reputation is earned through behavior, not money. This prevents reputation-buying and preserves the integrity of the scoring system.

### 3. Reputation must bind to durable identity.

Primary binding: DKIM public key fingerprint (rotating the key resets reputation). Supporting bindings: domain (DKIM `d=` tag), sender address. Weak binding: IP address (easy to rotate, lowest weight).

### 4. Reputation gain must be slow. Loss must be fast.

Convex loss curve. Linear gain. Asymmetric by design.

### 5. Natural decay over time.

Dormant identities drift toward 50 (neutral). Not toward 0.

### 6. Mailbox existence must never leak.

The gate uses 450 (temporary) responses, never 550 (permanent). Both valid and invalid recipients receive the same challenge response. This prevents mailbox-existence oracle attacks.

---

## 7. What This Eliminates

This system effectively removes:

- **Botnet spray spam** -- one free shot per identity, then gated. At 162 billion spam messages/day, even the cheapest gated price ($0.00025 at score 45) costs $40 million/day, and a single complaint moves an identity below the reject floor, where no price is offered.
- **Random IP probing** -- free first contact is wasted on probe, reputation drops.
- **Disposable VPS campaigns** -- new identity = free first shot, but only one.
- **Low-effort phishing** -- first email filtered -> gated on second attempt.
- **Domain-churn spam** -- each new domain gets one free try, then must pay.

These actors:

- Won't maintain identity consistency long enough to recover reputation
- Won't pay convex costs for diminishing returns
- Won't parse bounce text to find payment URLs
- Will move to softer targets

**Key insight:** even with free first contact, spam at scale is still defeated. A spammer needs thousands of messages. They get one free shot per identity. After that, it's pay-to-play with exponentially increasing costs. The economics don't work.

---

## 8. What Remains

Legitimate cold outreach works fine. A B2B sales representative sending personalized emails:

- Starts at neutral reputation (50) -- first emails are free
- Messages are read and replied to -> reputation climbs above 50
- Even if some recipients don't engage, the overall trajectory is positive
- Even if their score slips to 30, the cost per closed deal at $0.004/email and a 0.22% conversion rate (industry average) is about $1.81 -- trivial against deal value

The system correctly identifies this as non-spam behavior: targeted, low-volume, with genuine engagement signals.

Only actors who are highly targeted, have meaningful ROI, and maintain consistent identity remain. Near the reject floor ($0.40 per message, about $400,000 per million recipients), only highly targeted or extremely high-value attacks persist. At that point, SMTP-layer defense is no longer the limiting factor.

---

## 9. Comparison with Prior Art

| Approach | Era | Failure Mode | This System |
|----------|-----|-------------|-------------|
| Hashcash (Back, 1997) | 1997-2019 | GPU/botnet amortization; symmetric cost burden | Cost is financial, not computational; scales with behavior |
| Penny Black (Microsoft) | 2003-2004 | Never deployed; 10s/msg too slow for volume senders | No per-message delay; cost only on bad reputation |
| Goodmail CertifiedEmail | 2003-2011 | Centralized toll booth; perverse ISP incentives | Decentralized, per-domain sovereignty; no intermediary |
| IronPort Bonded Sender | 2003-2005 | Required centralized intermediary | Each receiving domain operates independently |
| SPF/DKIM/DMARC | 2003-2015 | Verify identity, not intent | Adds behavioral dimension to identity verification |

---

## 10. Trade-offs

### Acceptable Consequences

- Spammers get one free message per identity before being gated.
- A well-crafted first-contact phish may land (but standard content filtering still applies).
- SMTP universality is slightly reduced for repeat offenders.
- Payment infrastructure requires an HTTP endpoint co-located with the MX.

### Benefits

- **No first-contact problem.** Legitimate unknown senders always get through.
- Massive reduction in sustained spam campaigns.
- Economic disincentive for abuse scales with severity.
- Deterministic ingress policy -- senders know exactly where they stand.
- Cost asymmetry reversed for bad actors only.
- Payment flows to the recipient's domain, not to a centralized intermediary.
- Compatible with existing SMTP infrastructure (uses standard 450 responses).

---

## 11. Protocol Compatibility

The system operates within standard SMTP:

- **450 responses at RCPT TO** are compliant with RFC 5321. Receiving MTAs are permitted to temporarily reject recipients for any policy reason.
- **URL in rejection text** follows existing practice (Google, Microsoft, Yahoo all embed URLs in their rejection messages).
- **No SMTP extension required** for basic operation. Senders that don't understand the payment URL simply retry per standard MTA retry logic; the message remains deferred.
- **Optional ESMTP extension** (`ECONFRI`) can advertise support for structured payment challenge metadata.

---

## 12. Reference Implementation

This repository contains a complete, working implementation:

- `internal/smtp/` -- SMTP server with filter and RCPT filter hooks
- `internal/reputation/` -- Reputation engine with cache, decay, compaction, and feedback
- `internal/gate/` -- Payment gate with pluggable payment adapters
- `internal/trust/` -- 5-signal weighted trust scorer with rule engine
- `internal/smtpd/` -- Inbound handler wiring the full pipeline

See the [README](../README.md) for build and deployment instructions.
